# Vendored data of nf-fastpath

Built by `scripts/build_fastpath_data.py`. Do not edit by hand.

## psl_icann.txt

- Source: Public Suffix List, https://publicsuffix.org/list/public_suffix_list.dat
- Version 2026-12-18_13-31-53_UTC, commit 12c041cdee5e0c1f58bbb79e9b5bb8866d556023, SHA-256 of the downloaded file 6b5c49ce1c462b04ebeab445561f046fba96546de629df84c0b10765015d278c
- Licence: Mozilla Public License 2.0 (https://mozilla.org/MPL/2.0/). The file is the ICANN section of the list with comments removed and non-ASCII rules dropped; it stays under the MPL 2.0 and no other file in this directory is derived from it.

## sites.tsv

- Source: Tranco list, https://tranco-list.eu (daily top 1M), downloaded 2026-12-19, list of 2026-12-18; SHA-256 of top-1m.csv 516b8b41fd1ffcc583b2862119d773f7eb2f235b69f4f94be113c967f29d8918
- Use: the top 30000 registrable domains, reduced to one row per brand label (best rank wins): `label`, `domain`, `rank`, `dict`.
- Licence: Tranco is released under CC BY-NC 4.0 (non-commercial; the project is experimental). Cite: Le Pochat et al., "Tranco: A Research-Oriented Top Sites Ranking Hardened Against Manipulation", NDSS 2019.
- `dict` is 1 when the label is an English word in /usr/share/dict/words.
- The data is only used offline for brand to domain matching; nothing leaves the machine.

## brands.tsv

Hand-written spoken service names that are not a bare brand label (google calendar, gmail). No third-party data.
