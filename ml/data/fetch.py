#!/usr/bin/env python3
"""Resumable, budget-aware dataset fetcher for NightFoll.

Reads ml/data/manifest.yaml and downloads datasets from the Hugging Face Hub into
<data_root>/raw/<name>, extracting archives into <data_root>/x/<name>.

Safety rules (see docs/architecture.md section 7):
  * pre-flight: free disk must be at least 1.5x the remaining bytes, the data root must stay
    inside the host budget, and on the laptop the Windows C: drive must keep a free reserve
    (the WSL virtual disk grows on C:, so WSL free space is not the real limit)
  * resumable: every file is skipped when it already exists with the right size
  * integrity: size check for every file, sha256 check for LFS files (manifest tree sha)
  * extraction: one archive at a time, zip-slip and symlink guards, CRC checked while reading,
    archive deleted only when the manifest says so and only after extraction succeeded
  * per-dataset log at <data_root>/logs/<name>.log and state at <data_root>/state/<name>.json

Usage:
  python3 ml/data/fetch.py --dry-run                 print plan and total bytes for this host
  python3 ml/data/fetch.py --only groundcua,toolace  fetch some datasets
  python3 ml/data/fetch.py --pin                     refresh revision and sizes in the manifest
  python3 ml/data/fetch.py --status                  per-dataset state and disk usage
"""

from __future__ import annotations

import argparse
import bisect
import fnmatch
import hashlib
import io
import json
import os
import random
import platform
import shutil
import struct
import subprocess
import sys
import tarfile
import urllib.parse
import threading
import time
import zlib
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

import yaml

MANIFEST = Path(__file__).with_name("manifest.yaml")
GB = 1e9
SMALL_FILE_BYTES = 16 << 20
_TLS = threading.local()


# ---------------------------------------------------------------- helpers

def detect_host() -> str:
    if platform.system() == "Darwin":
        return "mac"
    return "kaggle" if Path("/kaggle").exists() else "laptop"


def load_token() -> str | None:
    tok = os.environ.get("HF_TOKEN")
    if tok:
        return tok.strip()
    p = Path.home() / ".cache/huggingface/token"
    if p.exists():
        return p.read_text().strip()
    if platform.system() == "Darwin":
        r = subprocess.run(
            ["security", "find-generic-password", "-a", os.environ.get("USER", ""), "-s",
             "nightfoll-hf-token", "-w"], capture_output=True, text=True)
        if r.returncode == 0:
            return r.stdout.strip()
    return None


def load_manifest() -> dict:
    return yaml.safe_load(MANIFEST.read_text())


def human(n: float) -> str:
    return f"{n / GB:.2f} GB" if n >= 1e8 else f"{n / 1e6:.1f} MB"


def free_bytes(path: Path) -> int:
    path.mkdir(parents=True, exist_ok=True)
    return shutil.disk_usage(path).free


def dir_bytes(path: Path) -> int:
    total = 0
    if not path.exists():
        return 0
    for root, _dirs, files in os.walk(path):
        for f in files:
            try:
                total += os.lstat(os.path.join(root, f)).st_size
            except OSError:
                pass
    return total


def windows_c_free() -> int | None:
    """Free bytes on C: as seen from WSL (drvfs mount, works without interop) or native Windows."""
    for mount in ("/mnt/c", "C:\\"):
        try:
            if os.path.exists(mount):
                return shutil.disk_usage(mount).free
        except OSError:
            continue
    cmds = [["powershell.exe", "-NoProfile", "-Command", "(Get-PSDrive C).Free"],
            ["/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe", "-NoProfile",
             "-Command", "(Get-PSDrive C).Free"]]
    for c in cmds:
        try:
            r = subprocess.run(c, capture_output=True, text=True, timeout=30)
            if r.returncode == 0 and r.stdout.strip().isdigit():
                return int(r.stdout.strip())
        except (OSError, subprocess.TimeoutExpired):
            continue
    return None


_RAM_CACHE = {"t": 0.0, "v": None}
MIN_RAM_BYTES = 2500 * 10**6


def windows_available_ram() -> int | None:
    """Available physical RAM on the Windows host (laptop), or WSL MemAvailable as a fallback."""
    now = time.time()
    if now - _RAM_CACHE["t"] < 20:
        return _RAM_CACHE["v"]
    val = None
    if platform.system() == "Linux":
        for exe in ("powershell.exe", "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe"):
            try:
                r = subprocess.run([exe, "-NoProfile", "-Command",
                                    "(Get-Counter '\\Memory\\Available MBytes').CounterSamples.CookedValue"],
                                   capture_output=True, text=True, timeout=45)
                if r.returncode == 0 and r.stdout.strip():
                    val = int(float(r.stdout.strip().replace(",", "."))) * 1000000
                    break
            except (OSError, subprocess.TimeoutExpired):
                continue
        if val is None:
            try:
                for line in open("/proc/meminfo"):
                    if line.startswith("MemAvailable:"):
                        val = int(line.split()[1]) * 1024
            except OSError:
                pass
    _RAM_CACHE.update(t=now, v=val)
    return val


def wait_for_ram(log, host: str) -> None:
    """Pause (sleep) while available Windows RAM is below 2.5 GB so the model host keeps its memory."""
    if host != "laptop":
        return
    while True:
        v = windows_available_ram()
        if v is None or v >= MIN_RAM_BYTES:
            return
        log(f"paused: available RAM {v / GB:.2f} GB < {MIN_RAM_BYTES / GB:.1f} GB")
        _RAM_CACHE["t"] = 0.0
        time.sleep(30)


def drop_cache(path) -> None:
    """fsync then tell the kernel to drop the file's page cache (no root needed). WSL2 hands cache
    back to Windows slowly, so downloaded data must not sit in RAM."""
    try:
        fd = os.open(path, os.O_RDONLY)
        try:
            os.fsync(fd)
            os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
        finally:
            os.close(fd)
    except (OSError, AttributeError):
        pass


class CacheDropper(threading.Thread):
    """Every `every` seconds drop the page cache of files written recently (and partial downloads)."""

    def __init__(self, root: Path, every: float = 20.0, window: float = 180.0):
        super().__init__(daemon=True)
        self.root, self.every, self.window = root, every, window
        self.stop_evt = threading.Event()

    def run(self) -> None:
        while not self.stop_evt.wait(self.every):
            now = time.time()
            for sub in ("raw", "x", "processed"):
                for dp, _d, fs in os.walk(self.root / sub):
                    for f in fs:
                        p = os.path.join(dp, f)
                        try:
                            if f.endswith((".incomplete", ".part")) or now - os.lstat(p).st_mtime < self.window:
                                drop_cache(p)
                        except OSError:
                            pass


class Logger:
    def __init__(self, path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        self.path = path
        self.lock = threading.Lock()

    def __call__(self, msg: str) -> None:
        line = f"{time.strftime('%Y-%m-%d %H:%M:%S')} {msg}"
        with self.lock:
            try:
                with open(self.path, "a") as f:
                    f.write(line + "\n")
            except OSError:  # e.g. scratch disk gone read-only: still show the line on stdout
                pass
        print(line, flush=True)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(8 << 20):
            h.update(chunk)
    return h.hexdigest()


def safe_join(root: Path, name: str) -> Path:
    """Resolve an archive member name below root, refusing absolute paths and traversal."""
    if name.startswith(("/", "\\")) or ".." in Path(name.replace("\\", "/")).parts:
        raise ValueError(f"unsafe archive path: {name!r}")
    dest = (root / name).resolve()
    if root.resolve() not in dest.parents and dest != root.resolve():
        raise ValueError(f"archive path escapes target: {name!r}")
    return dest


# ---------------------------------------------------------------- hub listing

def hub_files(api, repo: str, revision: str | None, patterns: list[str]) -> list[dict]:
    """Return [{path, size, sha256}] for files matching patterns (full pagination)."""
    out = []
    for e in api.list_repo_tree(repo, repo_type="dataset", revision=revision, recursive=True):
        if not hasattr(e, "size") or e.__class__.__name__ != "RepoFile":
            continue
        if any(fnmatch.fnmatch(e.path, p) for p in patterns):
            sha = e.lfs.sha256 if getattr(e, "lfs", None) else None
            out.append({"path": e.path, "size": e.size, "sha256": sha})
    return sorted(out, key=lambda d: d["path"])


# ---------------------------------------------------------------- split zip (central directory parser)

class SplitFile(io.RawIOBase):
    """Read-only view of consecutive part files as one contiguous file."""

    def __init__(self, paths: list[Path], sizes: list[int]):
        self.paths, self.sizes = paths, sizes
        self.prefix = [0]
        for s in sizes:
            self.prefix.append(self.prefix[-1] + s)
        self.pos = 0
        self._cur = None
        self._cur_i = -1

    def readable(self): return True
    def seekable(self): return True
    def tell(self): return self.pos

    def seek(self, off, whence=0):
        self.pos = off if whence == 0 else self.pos + off if whence == 1 else self.prefix[-1] + off
        return self.pos

    def readinto(self, b):
        if self.pos >= self.prefix[-1]:
            return 0
        i = bisect.bisect_right(self.prefix, self.pos) - 1
        if i != self._cur_i:
            if self._cur:
                self._cur.close()
            if not self.paths[i].exists() or self.paths[i].stat().st_size != self.sizes[i]:
                raise FileNotFoundError(f"part {i} missing: {self.paths[i]}")
            self._cur, self._cur_i = open(self.paths[i], "rb"), i
        self._cur.seek(self.pos - self.prefix[i])
        n = min(len(b), self.prefix[i + 1] - self.pos)
        data = self._cur.read(n)
        b[: len(data)] = data
        self.pos += len(data)
        return len(data)

    def read(self, n=-1):
        """Read exactly n bytes across part boundaries (RawIOBase.read stops at one part)."""
        if n is None or n < 0:
            n = self.prefix[-1] - self.pos
        buf = bytearray()
        while len(buf) < n and self.pos < self.prefix[-1]:
            b = bytearray(n - len(buf))
            got = self.readinto(b)
            if got == 0:
                break
            buf += b[:got]
        return bytes(buf)

    def close(self):
        if self._cur:
            self._cur.close()
            self._cur = None
            self._cur_i = -1


def parse_split_central_directory(f: SplitFile) -> list[dict]:
    """Parse a (zip64) central directory of a split zip. Python's zipfile refuses multi-disk."""
    total = f.prefix[-1]
    tail_len = min(total, 1 << 20, f.sizes[-1])
    f.seek(total - tail_len)
    tail = f.read(tail_len)
    i = tail.rfind(b"PK\x05\x06")
    if i < 0:
        raise ValueError("end of central directory not found")
    (_s, _disk, cd_disk, _n_disk, n_total, cd_size, cd_off, _cl) = struct.unpack("<IHHHHIIH", tail[i:i + 22])
    j = tail.rfind(b"PK\x06\x07", 0, i)
    if j >= 0:  # zip64 locator
        _sig, _d, z64_off, _nd = struct.unpack("<IIQI", tail[j:j + 20])
        # the locator offset is relative to its disk; only the last part is on disk at this point
        z64_abs_candidates = [f.prefix[min(_d, len(f.prefix) - 2)] + z64_off, total - (len(tail) - tail.rfind(b"PK\x06\x06"))]
        rec = None
        for cand in z64_abs_candidates:
            if not (0 <= cand < total):
                continue
            f.seek(cand)
            hdr = f.read(56)
            if hdr[:4] == b"PK\x06\x06":
                rec = hdr
                break
        if rec is None:
            raise ValueError("zip64 end record not found")
        (_sg, _sz, _vm, _vn, _dn, cd_disk, _ne, n_total, cd_size, cd_off) = struct.unpack("<IQHHIIQQQQ", rec[:56])
    f.seek(f.prefix[cd_disk] + cd_off)
    cd = f.read(cd_size)
    entries, p = [], 0
    while p < len(cd) and cd[p:p + 4] == b"PK\x01\x02":
        (_sig, _vm, _vn, flags, method, _t, _d, crc, csize, usize, fnl, exl, cml, disk, _ia, _ea,
         off) = struct.unpack("<IHHHHHHIIIHHHHHII", cd[p:p + 46])
        name = cd[p + 46:p + 46 + fnl].decode("utf-8" if flags & 0x800 else "cp437", "replace")
        extra = cd[p + 46 + fnl:p + 46 + fnl + exl]
        q = 0
        while q + 4 <= len(extra):
            eid, esz = struct.unpack("<HH", extra[q:q + 4])
            if eid == 1:
                z, k = extra[q + 4:q + 4 + esz], 0
                if usize == 0xFFFFFFFF:
                    usize, k = struct.unpack("<Q", z[k:k + 8])[0], k + 8
                if csize == 0xFFFFFFFF:
                    csize, k = struct.unpack("<Q", z[k:k + 8])[0], k + 8
                if off == 0xFFFFFFFF:
                    off, k = struct.unpack("<Q", z[k:k + 8])[0], k + 8
                if disk == 0xFFFF:
                    disk = struct.unpack("<I", z[k:k + 4])[0]
            q += 4 + esz
        entries.append({"name": name, "method": method, "crc": crc, "csize": csize, "usize": usize,
                        "start": f.prefix[disk] + off, "fnl": fnl, "flags": flags})
        p += 46 + fnl + exl + cml
    if len(entries) != n_total:
        raise ValueError(f"central directory entries {len(entries)} != expected {n_total}")
    return entries


def extract_split_entry(f: SplitFile, e: dict, dest: Path) -> None:
    f.seek(e["start"])
    lh = f.read(30)
    if lh[:4] != b"PK\x03\x04":
        raise ValueError(f"bad local header for {e['name']} at {e['start']}")
    fnl, exl = struct.unpack("<HH", lh[26:30])
    f.seek(e["start"] + 30 + fnl + exl)
    d = zlib.decompressobj(-15) if e["method"] == 8 else None
    if e["method"] not in (0, 8):
        raise ValueError(f"unsupported compression {e['method']} for {e['name']}")
    remaining, crc, written = e["csize"], 0, 0
    tmp = dest.with_name(dest.name + ".part")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with open(tmp, "wb") as out:
        while remaining > 0:
            chunk = f.read(min(1 << 20, remaining))
            if not chunk:
                raise EOFError(f"short read in {e['name']}")
            remaining -= len(chunk)
            data = d.decompress(chunk) if d else chunk
            crc = zlib.crc32(data, crc)
            written += len(data)
            out.write(data)
        if d:
            tail = d.flush()
            crc = zlib.crc32(tail, crc)
            written += len(tail)
            out.write(tail)
    if crc & 0xFFFFFFFF != e["crc"] or written != e["usize"]:
        tmp.unlink(missing_ok=True)
        raise ValueError(f"CRC or size mismatch for {e['name']}")
    drop_cache(tmp)
    os.replace(tmp, dest)


# ---------------------------------------------------------------- fetcher

class Throttle:
    """Paced request lane for one Hugging Face token. Hugging Face allows about 5000 resolve requests per
    5 minutes per account (about 16 a second), so starts are spaced 1/rps apart instead of bursting.
    A 429 opens a cooldown that every worker on this lane honours (Retry-After, else exponential) and cuts
    rps by 20 percent; 5 quiet minutes raise it by 10 percent up to max_rps."""

    def __init__(self, token: str | None, rps: float = 14.0):
        self.token = token
        self.max_rps = self.rps = rps
        self.next_t = 0.0
        self.cool_until = 0.0
        self.last_change = time.time()
        self.lock = threading.Lock()
        self.n429 = 0
        self.n_ok = 0

    def ready_at(self) -> float:
        return max(self.next_t, self.cool_until)

    def acquire(self) -> None:
        with self.lock:
            t = max(time.time(), self.ready_at())
            self.next_t = t + 1.0 / self.rps
        while True:
            now = time.time()
            t = max(t, self.cool_until)
            if now >= t:
                return
            time.sleep(min(5.0, t - now))

    def release(self, ok: bool, wait: float = 0.0) -> None:
        with self.lock:
            now = time.time()
            if ok:
                self.n_ok += 1
                if now - self.last_change > 300 and self.rps < self.max_rps:
                    self.rps = min(self.max_rps, self.rps * 1.1)
                    self.last_change = now
            else:
                self.n429 += 1
                if now - self.last_change > 20:  # one cut per burst of 429s
                    self.rps = max(3.0, self.rps * 0.8)
                    self.last_change = now
                self.cool_until = max(self.cool_until, now + wait)


def retry_wait(resp, attempt: int) -> float:
    """Seconds to wait after a 429: Retry-After when sent, else exponential from 10 s, capped at 5 min, with jitter."""
    ra = 0.0
    if resp is not None:
        try:
            ra = float(resp.headers.get("retry-after", "0"))
        except ValueError:
            ra = 0.0
    return min(300.0, max(ra, 10.0 * 1.6 ** min(attempt, 10))) * (1 + random.random() * 0.5)


class Fetcher:
    def __init__(self, manifest: dict, host: str, root: Path | None, dry: bool, verify_sha: bool,
                 workers: int | None, quiet: bool = False):
        from huggingface_hub import HfApi
        self.m, self.host, self.dry, self.verify_sha = manifest, host, dry, verify_sha
        self.budget = manifest["budgets"][host]
        self.root = (root or Path(os.path.expanduser(self.budget["data_root"]))).resolve()
        self.workers = min(workers or self.budget["max_workers"], self.budget.get("worker_cap", 4))
        self.token = load_token()
        self.api = HfApi(token=self.token)
        self.lanes = [Throttle(self.token)]
        t2 = Path(os.environ.get("NF_HF_TOKEN2_FILE", "~/.cache/huggingface/token2")).expanduser()
        if t2.exists() and t2.read_text().strip():  # second account: its own rate limit bucket
            self.lanes.append(Throttle(t2.read_text().strip()))
        self.skipped: dict[str, list[str]] = {}
        os.environ.setdefault("HF_XET_CHUNK_CACHE_SIZE_BYTES", str(256 << 20))
        if not dry and host in ("mac", "laptop"):
            CacheDropper(self.root).start()
        os.environ.setdefault("HF_HUB_DISABLE_PROGRESS_BARS", "1")

    # paths
    def raw(self, name): return self.root / "raw" / name
    def xdir(self, name): return self.root / "x" / name

    def log(self, name) -> Logger:
        return Logger(self.root / "logs" / f"{name}.log")

    def write_state(self, name: str, **kw) -> None:
        p = self.root / "state" / f"{name}.json"
        try:
            p.parent.mkdir(parents=True, exist_ok=True)
            cur = json.loads(p.read_text()) if p.exists() else {}
            cur.update(kw, updated=time.strftime("%Y-%m-%dT%H:%M:%S"))
            p.write_text(json.dumps(cur, indent=1))
        except OSError as ex:  # never let a state write hide the real error
            print(f"state write failed ({p}): {ex}", flush=True)

    def read_state(self, name: str) -> dict:
        p = self.root / "state" / f"{name}.json"
        return json.loads(p.read_text()) if p.exists() else {}

    def selected(self, only: list[str] | None) -> list[str]:
        ok_hosts = {self.host} | ({"laptop"} if self.host in ("kaggle", "vast") else set())
        names = [n for n, d in self.m["datasets"].items() if ok_hosts & set(d.get("hosts", []))]
        names.sort(key=lambda n: self.m["datasets"][n].get("priority") == "low")  # stable: low priority last
        if only:
            unknown = [o for o in only if o not in self.m["datasets"]]
            if unknown:
                sys.exit(f"unknown datasets: {unknown}")
            names = [n for n in only if n in names]
        return names

    # plan
    def plan_one(self, name: str) -> dict:
        d = self.m["datasets"][name]
        files = hub_files(self.api, d["repo"], d.get("revision") or None, d["allow_patterns"])
        have, need = 0, 0
        for fl in files:
            lp = self.raw(name) / fl["path"]
            if lp.exists() and lp.stat().st_size == fl["size"]:
                have += fl["size"]
            else:
                need += fl["size"]
        arch = d.get("archive")
        stream = d.get("stream_sample")
        extra_peak = 0
        if arch and not arch.get("delete_archive"):
            extra_peak = need  # archive stays and extraction doubles it
        elif arch:
            extra_peak = need  # transient: archive plus extracted copy of the largest unit
        return {"name": name, "files": files, "total": sum(f["size"] for f in files), "have": have,
                "need": need, "extra_peak": extra_peak, "stream": bool(stream)}

    def preflight(self, plans: list[dict]) -> None:
        free = free_bytes(self.root)
        used = dir_bytes(self.root / "raw") + dir_bytes(self.root / "x")
        need = sum(p["need"] for p in plans)
        final = used + need + sum(p["extra_peak"] for p in plans if p["extra_peak"] and p["name"] in
                                  [n for n, d in self.m["datasets"].items() if d.get("archive") and not d["archive"].get("delete_archive")])
        budget = self.budget["max_data_gb"] * GB
        problems = []
        if free < 1.5 * need:
            problems.append(f"free disk {human(free)} < 1.5 x remaining {human(need)}")
        if used + need > budget:
            problems.append(f"data root would reach {human(used + need)}, budget {human(budget)}")
        if final > budget:
            problems.append(f"peak with kept archives {human(final)} exceeds budget {human(budget)}")
        if "min_c_free_gb" in self.budget and not self.dry:
            cfree = windows_c_free()
            if cfree is None:
                problems.append("cannot read free space of C: (needed on the laptop)")
            elif cfree - need < self.budget["min_c_free_gb"] * GB:
                problems.append(f"C: free {human(cfree)} minus {human(need)} would drop below "
                                f"{self.budget['min_c_free_gb']} GB reserve")
        print(f"[preflight] used {human(used)} free {human(free)} need {human(need)} budget {human(budget)}")
        if problems:
            sys.exit("PREFLIGHT FAILED: " + "; ".join(problems))

    # download of one file with retry and verification
    def get_file(self, name: str, d: dict, fl: dict, log: Logger, max_attempts: int = 8, skip_ok: bool = False) -> Path | None:
        """Download one file on the least busy token lane. 429s are retried up to 60 times (each lane has a
        global cooldown and a paced rate), other errors up to max_attempts. With skip_ok a file that still
        fails is recorded (state/<name>.skipped.jsonl, written by run_one) and None is returned instead of
        failing the whole job."""
        from huggingface_hub import hf_hub_download
        lp = self.raw(name) / fl["path"]
        if lp.exists() and lp.stat().st_size == fl["size"]:
            return lp
        errs = rate = 0
        while True:
            wait_for_ram(log, self.host)
            lane = min(self.lanes, key=lambda x: x.ready_at())
            lane.acquire()
            resp = None
            try:
                if fl["size"] < SMALL_FILE_BYTES and d.get("fast_small", True):
                    self.fast_get(d, fl, lp, lane)
                    if self.verify_sha and fl["sha256"] and fl["size"] > 0 and sha256_file(lp) != fl["sha256"]:
                        lp.unlink()
                        raise IOError("sha256 mismatch")
                else:
                    hf_hub_download(d["repo"], fl["path"], repo_type="dataset", revision=d.get("revision") or None,
                                    local_dir=self.raw(name), token=lane.token)
                    if lp.stat().st_size != fl["size"]:
                        raise IOError(f"size {lp.stat().st_size} != {fl['size']}")
                    drop_cache(lp)
                    if self.verify_sha and fl["sha256"] and fl["size"] > 0 and sha256_file(lp) != fl["sha256"]:
                        lp.unlink()
                        raise IOError("sha256 mismatch")
                lane.release(True)
                return lp
            except Exception as ex:  # noqa: BLE001
                resp = getattr(ex, "response", None)
                limited = resp is not None and resp.status_code == 429
                if limited:
                    rate += 1
                    w = retry_wait(resp, rate)
                    lane.release(False, w)
                    if rate == 1 or rate % 10 == 0:
                        log(f"429 #{rate} {fl['path']}: cooldown {w:.0f}s, lane {self.lanes.index(lane)} now {lane.rps:.1f}/s")
                    exhausted = rate >= 60
                else:
                    errs += 1
                    lane.release(True)
                    log(f"retry {errs}/{max_attempts} {fl['path']}: {type(ex).__name__} {str(ex)[:160]}")
                    exhausted = errs >= max_attempts
                    if not exhausted:
                        time.sleep(min(60, 5 * errs) * (1 + random.random() * 0.3))
                if exhausted:
                    if not skip_ok:
                        raise RuntimeError(f"failed after retries: {fl['path']}") from ex
                    log(f"SKIPPED {fl['path']} after {rate} rate limits and {errs} errors")
                    self.skipped.setdefault(name, []).append(fl["path"])
                    return None

    def fast_get(self, d: dict, fl: dict, lp: Path, lane: Throttle) -> None:
        """One GET per small file over a pooled keep-alive client (hf_hub_download costs about
        2 s per file on the laptop link, which makes 100k-file repos impractical)."""
        import httpx
        clis = _TLS.__dict__.setdefault("clis", {})
        cli = clis.get(id(lane))
        if cli is None:
            cli = clis[id(lane)] = httpx.Client(follow_redirects=True, timeout=120,
                                                headers={"Authorization": f"Bearer {lane.token}"} if lane.token else {})
        rev = d.get("revision") or "main"
        url = f"https://huggingface.co/datasets/{d['repo']}/resolve/{rev}/{urllib.parse.quote(fl['path'])}"
        lp.parent.mkdir(parents=True, exist_ok=True)
        tmp = lp.with_name(lp.name + ".part")
        with cli.stream("GET", url) as r:
            r.raise_for_status()
            with open(tmp, "wb") as out:
                for chunk in r.iter_bytes(1 << 20):
                    out.write(chunk)
        if tmp.stat().st_size != fl["size"]:
            sz = tmp.stat().st_size
            tmp.unlink()
            raise IOError(f"size {sz} != {fl['size']}")
        drop_cache(tmp)
        os.replace(tmp, lp)

    def run_one(self, plan: dict) -> None:
        name = plan["name"]
        d = self.m["datasets"][name]
        log = self.log(name)
        self.write_state(name, status="downloading", total=plan["total"])
        try:
            if d.get("stream_sample"):
                for fl in plan["files"]:
                    self.get_file(name, d, fl, log)
                self.stream_sample(name, d, log)
            elif d.get("archive", {}).get("kind") == "splitzip":
                self.fetch_splitzip(name, d, plan["files"], log)
            elif d.get("archive"):
                for fl in plan["files"]:
                    lp = self.get_file(name, d, fl, log)
                    if lp.suffix in (".zip", ".tar"):
                        self.extract_archive(name, d, lp, log)
            else:
                todo = plan["files"]
                for pass_no in range(1, 4):  # later passes retry what the previous pass had to skip
                    self.skipped.pop(name, None)
                    with ThreadPoolExecutor(self.workers) as ex:
                        futs = {ex.submit(self.get_file, name, d, fl, log, 8, True): fl for fl in todo}
                        for i, fu in enumerate(as_completed(futs), 1):
                            fu.result()
                            if i % 2000 == 0:
                                log(f"pass {pass_no}: {i}/{len(futs)} files, rps {[round(x.rps, 1) for x in self.lanes]}, 429s {sum(x.n429 for x in self.lanes)}")
                    left = set(self.skipped.get(name, []))
                    if not left:
                        break
                    log(f"pass {pass_no}: {len(left)} files skipped, cooling down 120 s")
                    todo = [fl for fl in plan["files"] if fl["path"] in left]
                    time.sleep(120)
                sp = self.root / "state" / f"{name}.skipped.jsonl"
                sp.write_text("".join(json.dumps({"path": x}) + "\n" for x in sorted(self.skipped.get(name, []))))
                if self.skipped.get(name):
                    self.write_state(name, skipped=len(self.skipped[name]))
                    log(f"{len(self.skipped[name])} files skipped for good, listed in state/{name}.skipped.jsonl; the converter drops their rows")
            self.write_state(name, status="complete", bytes_on_disk=dir_bytes(self.raw(name)) + dir_bytes(self.xdir(name)))
            log("complete")
        except Exception as ex:  # noqa: BLE001
            log(f"FAILED: {type(ex).__name__}: {ex}")
            self.write_state(name, status="failed", error=str(ex)[:300])
            if not d.get("optional"):
                raise

    # ---- archives
    def extract_archive(self, name: str, d: dict, archive: Path, log: Logger) -> None:
        arch = d["archive"]
        target = self.xdir(name) / arch.get("extract_to", name)
        marker = self.xdir(name) / ".done" / (archive.name + ".json")
        if marker.exists():
            if arch.get("delete_archive") and archive.exists():
                archive.unlink()
            return
        target.mkdir(parents=True, exist_ok=True)
        n = 0
        log(f"extracting {archive.name}")
        if archive.suffix == ".zip":
            import zipfile
            with zipfile.ZipFile(archive) as zf:
                for zi in zf.infolist():
                    dest = safe_join(target, zi.filename)
                    if zi.is_dir():
                        dest.mkdir(parents=True, exist_ok=True)
                        continue
                    if (zi.external_attr >> 16) & 0o170000 == 0o120000:
                        continue  # symlink
                    if dest.exists() and dest.stat().st_size == zi.file_size:
                        n += 1
                        continue
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    tmp = dest.with_name(dest.name + ".part")
                    with zf.open(zi) as src, open(tmp, "wb") as out:  # CRC verified at EOF
                        shutil.copyfileobj(src, out, 1 << 20)
                    drop_cache(tmp)
                    os.replace(tmp, dest)
                    n += 1
        else:
            with tarfile.open(archive, "r:") as tf:
                for ti in tf:
                    if not (ti.isfile() or ti.isdir()):
                        continue
                    dest = safe_join(target, ti.name)
                    if ti.isdir():
                        dest.mkdir(parents=True, exist_ok=True)
                        continue
                    if dest.exists() and dest.stat().st_size == ti.size:
                        n += 1
                        continue
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    tmp = dest.with_name(dest.name + ".part")
                    with tf.extractfile(ti) as src, open(tmp, "wb") as out:
                        shutil.copyfileobj(src, out, 1 << 20)
                    if tmp.stat().st_size != ti.size:
                        raise IOError(f"short member {ti.name}")
                    drop_cache(tmp)
                    os.replace(tmp, dest)
                    n += 1
        marker.parent.mkdir(parents=True, exist_ok=True)
        marker.write_text(json.dumps({"archive": archive.name, "files": n}))
        log(f"extracted {n} files from {archive.name}")
        if arch.get("delete_archive"):
            archive.unlink()
            log(f"deleted {archive.name}")

    def fetch_splitzip(self, name: str, d: dict, files: list[dict], log: Logger) -> None:
        """Split zip (images.z01 .. images.zip): download part by part, extract what is complete,
        delete parts nothing still needs. The last part (images.zip) holds the central directory."""
        arch = d["archive"]
        target = self.xdir(name) / arch.get("extract_to", name)
        target.mkdir(parents=True, exist_ok=True)

        def sort_key(fl):
            b = os.path.basename(fl["path"])
            return (1, 0) if b.endswith(".zip") else (0, int(b.rsplit(".z", 1)[1]))

        parts = sorted(files, key=sort_key)
        paths = [self.raw(name) / p["path"] for p in parts]
        sizes = [p["size"] for p in parts]
        last = self.get_file(name, d, parts[-1], log)
        sf = SplitFile(paths, sizes)
        entries = [e for e in parse_split_central_directory(sf) if not e["name"].endswith("/")]
        log(f"central directory: {len(entries)} entries, {len(parts)} parts")
        wanted = self.wanted_images()
        if wanted is not None:
            entries = [e for e in entries if os.path.basename(e["name"]) in wanted]
            log(f"shard filter {os.environ.get('NF_ENTRY_SHARD')}: keeping {len(entries)} entries")
        for e in entries:
            e["end"] = e["start"] + 30 + e["fnl"] + 4096 + e["csize"]  # conservative end incl. header extra
            e["first_part"] = bisect.bisect_right(sf.prefix, e["start"]) - 1
            e["last_part"] = min(bisect.bisect_right(sf.prefix, e["end"]) - 1, len(parts) - 1)
        pending = []
        for e in entries:
            dest = safe_join(target, e["name"])
            if not (dest.exists() and dest.stat().st_size == e["usize"]):
                pending.append(e)
        log(f"pending entries: {len(pending)}")
        pending.sort(key=lambda e: e["start"])
        for i, fl in enumerate(parts):
            needed_now = [e for e in pending if e["first_part"] <= i]
            if not needed_now and i != len(parts) - 1:
                continue
            if i != len(parts) - 1:
                self.get_file(name, d, fl, log)
            ready = [e for e in pending if e["last_part"] <= i]
            if i == len(parts) - 1:
                ready = pending
            sf.close()
            sf = SplitFile(paths, sizes)
            for e in ready:
                extract_split_entry(sf, e, safe_join(target, e["name"]))
            log(f"part {i + 1}/{len(parts)}: extracted {len(ready)} entries")
            pending = [e for e in pending if e not in ready]
            # delete parts no remaining entry needs (keep the last part until the end)
            sf.close()
            keep_from = min((e["first_part"] for e in pending), default=len(parts) - 1)
            for j in range(0, min(i, keep_from)):
                if arch.get("delete_archive") and paths[j].exists():
                    paths[j].unlink()
                    log(f"deleted part {j + 1}")
        if pending:
            raise RuntimeError(f"{len(pending)} entries were not extracted")
        if arch.get("delete_archive") and last.exists():
            last.unlink()
        (self.xdir(name) / ".done").mkdir(parents=True, exist_ok=True)
        (self.xdir(name) / ".done" / "splitzip.json").write_text(json.dumps({"entries": len(entries)}))

    def wanted_images(self) -> set[str] | None:
        """AgentNet shard i/n (env NF_ENTRY_SHARD): the screenshot names of the trajectories this shard keeps
        (same hash as convert/pack.py in_shard on the row id agentnet:<task_id>), so only about 1/n of the
        archive is extracted and scratch disk stays far below what a full extraction needs."""
        sh = os.environ.get("NF_ENTRY_SHARD")
        if not sh:
            return None
        i, n = (int(x) for x in sh.split("/"))
        meta = self.raw("agentnet_meta") / "agentnet_win_mac_18k.jsonl"
        out: set[str] = set()
        with open(meta) as f:
            for line in f:
                d = json.loads(line)
                if int(hashlib.sha1(f"agentnet:{d['task_id']}".encode()).hexdigest()[:8], 16) % n == i:
                    out.update(s["image"] for s in d["traj"])
        return out

    def stream_sample(self, name: str, d: dict, log: Logger) -> None:
        """Read the first N trajectories of some tar.zst shards by range requests; store only those."""
        import zstandard
        from huggingface_hub import HfFileSystem
        cfg = d["stream_sample"]
        target = self.xdir(name) / cfg["extract_to"]
        fs = HfFileSystem(token=self.token)
        for shard in cfg["shards"]:
            tag = shard.split("/")[-1].replace(".tar.zst", "")
            marker = self.xdir(name) / ".done" / f"{tag}.json"
            if marker.exists():
                continue
            rev = f"@{d['revision']}" if d.get("revision") else ""
            url = f"datasets/{d['repo']}{rev}/{shard}"
            limit = cfg["trajectories_per_shard"]
            seen, n_files = [], 0
            with fs.open(url, "rb", block_size=16 << 20) as raw:
                with zstandard.ZstdDecompressor().stream_reader(raw) as zr:
                    with tarfile.open(fileobj=zr, mode="r|") as tf:
                        for ti in tf:
                            if not ti.isfile():
                                continue
                            parts = ti.name.split("/")
                            if len(parts) < 4:
                                continue
                            traj = "/".join(parts[:3])
                            if traj not in seen:
                                if len(seen) >= limit:
                                    break
                                seen.append(traj)
                            dest = safe_join(target / tag, ti.name)
                            dest.parent.mkdir(parents=True, exist_ok=True)
                            with tf.extractfile(ti) as src, open(dest, "wb") as out:
                                shutil.copyfileobj(src, out, 1 << 20)
                            n_files += 1
            marker.parent.mkdir(parents=True, exist_ok=True)
            marker.write_text(json.dumps({"shard": shard, "trajectories": len(seen), "files": n_files}))
            log(f"sampled {len(seen)} trajectories ({n_files} files) from {shard}")


# ---------------------------------------------------------------- commands

def cmd_pin(args) -> None:
    from huggingface_hub import HfApi
    man = load_manifest()
    api = HfApi(token=load_token())
    for name, d in man["datasets"].items():
        info = api.dataset_info(d["repo"])
        files = hub_files(api, d["repo"], info.sha, d["allow_patterns"])
        if d.get("stream_sample"):
            sizes = {f.path: f.size for f in api.list_repo_tree(d["repo"], path_in_repo="shards", repo_type="dataset", revision=info.sha)}
            d["stream_sample"]["shard_bytes"] = [sizes.get(s) for s in d["stream_sample"]["shards"]]
        d["revision"] = info.sha
        d["expected_bytes"] = sum(f["size"] for f in files)
        d["expected_files"] = len(files)
        print(f"{name:28s} {info.sha[:10]} {d['expected_bytes'] / GB:9.3f} GB {len(files):7d} files")
    header = ("# NightFoll data manifest. Edit entries by hand, then run `python3 ml/data/fetch.py --pin`\n"
              "# to refresh revision, expected_bytes and expected_files from the Hugging Face API.\n")
    MANIFEST.write_text(header + yaml.safe_dump(man, sort_keys=False, width=120))


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", choices=["mac", "laptop", "kaggle", "vast"], default=detect_host())
    ap.add_argument("--root", type=Path, help="override data root")
    ap.add_argument("--only", help="comma separated dataset names")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--pin", action="store_true")
    ap.add_argument("--status", action="store_true")
    ap.add_argument("--no-sha", action="store_true", help="skip sha256 verification of LFS files")
    ap.add_argument("--workers", type=int)
    args = ap.parse_args()

    if args.pin:
        return cmd_pin(args)
    man = load_manifest()
    f = Fetcher(man, args.host, args.root, args.dry_run, not args.no_sha, args.workers)
    only = args.only.split(",") if args.only else None
    names = f.selected(only)

    if args.status:
        print(f"host={args.host} root={f.root} used={human(dir_bytes(f.root))} free={human(free_bytes(f.root))}")
        for n in names:
            st = f.read_state(n)
            print(f"{n:28s} {st.get('status', 'not started'):12s} {human(dir_bytes(f.raw(n)) + dir_bytes(f.xdir(n)))}")
        return

    plans = [f.plan_one(n) for n in names]
    print(f"host={args.host} root={f.root} workers={f.workers}")
    print(f"{'dataset':28s} {'role':12s} {'total':>10s} {'have':>10s} {'remaining':>10s}")
    for p in plans:
        d = man["datasets"][p["name"]]
        print(f"{p['name']:28s} {d['role']:12s} {human(p['total']):>10s} {human(p['have']):>10s} {human(p['need']):>10s}"
              + ("  (streamed prefix only)" if p["stream"] else ""))
    print(f"TOTAL download {human(sum(p['total'] for p in plans))}, remaining {human(sum(p['need'] for p in plans))}")
    f.preflight(plans)
    if args.dry_run:
        return
    failures = []
    for p in plans:
        try:
            f.run_one(p)
        except Exception as ex:  # noqa: BLE001
            failures.append((p["name"], str(ex)[:200]))
    if failures:
        print("FAILURES:", failures)
        sys.exit(1)


if __name__ == "__main__":
    main()
