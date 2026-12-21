//! `uiautomator dump` XML to the `ui_tree` text the agent already parses.
//!
//! Output line (same grammar as the macOS executor, parsed by `nf-screen::parse_tree`):
//!
//! ```text
//!   e12 Button "Like" @940,1200,120,120 [checkable]
//! ```
//!
//! `eN Role "label" ="value" @x,y,w,h [flags]`. Frames are physical pixels (spec 0.4.0 Android
//! convention). Flags are `disabled`, `focused`, `selected` (the three the agent reads) plus
//! `checked`, `checkable` (checkable and not checked), `scrollable`. Resource ids stay out of the
//! text (an id could contain a flag word) and go into the `ids` result field instead.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub l: i64,
    pub t: i64,
    pub r: i64,
    pub b: i64,
}

impl Rect {
    pub fn w(&self) -> i64 {
        self.r - self.l
    }
    pub fn h(&self) -> i64 {
        self.b - self.t
    }
    pub fn center(&self) -> (i64, i64) {
        ((self.l + self.r) / 2, (self.t + self.b) / 2)
    }
    pub fn is_empty(&self) -> bool {
        self.w() <= 0 || self.h() <= 0
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        Rect {
            l: self.l.max(o.l),
            t: self.t.max(o.t),
            r: self.r.min(o.r),
            b: self.b.min(o.b),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UiNode {
    pub class: String,
    pub package: String,
    pub text: String,
    pub desc: String,
    pub resource_id: String,
    pub bounds: Rect,
    pub clickable: bool,
    pub long_clickable: bool,
    pub checkable: bool,
    pub checked: bool,
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    pub scrollable: bool,
    pub selected: bool,
    pub password: bool,
    pub children: Vec<UiNode>,
}

/// A parsed dump: the top-level windows and the display rotation the dump reports.
#[derive(Debug, Clone, Default)]
pub struct Hierarchy {
    pub roots: Vec<UiNode>,
    pub rotation: Option<i64>,
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tail.find(';') {
            Some(j) if j <= 10 => {
                let ent = &tail[1..j];
                let rep = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    e if e.starts_with("#x") || e.starts_with("#X") => {
                        u32::from_str_radix(&e[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
                    }
                    e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                match rep {
                    Some(c) => {
                        out.push(c);
                        rest = &tail[j + 1..];
                    }
                    None => {
                        out.push('&');
                        rest = &tail[1..];
                    }
                }
            }
            _ => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse `name="value"` pairs of one tag body.
fn parse_attrs(body: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i] != b'=' && !(b[i] as char).is_whitespace() {
            i += 1;
        }
        let name = &body[start..i];
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            continue;
        }
        i += 1;
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= b.len() || (b[i] != b'"' && b[i] != b'\'') {
            continue;
        }
        let q = b[i];
        i += 1;
        let vstart = i;
        while i < b.len() && b[i] != q {
            i += 1;
        }
        if !name.is_empty() {
            m.insert(name.to_string(), unescape(&body[vstart..i.min(b.len())]));
        }
        i += 1;
    }
    m
}

fn parse_bounds(s: &str) -> Rect {
    // "[l,t][r,b]"
    let nums: Vec<i64> = s
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.parse().ok())
        .collect();
    if nums.len() == 4 {
        Rect {
            l: nums[0],
            t: nums[1],
            r: nums[2],
            b: nums[3],
        }
    } else {
        Rect::default()
    }
}

fn node_from(a: &HashMap<String, String>) -> UiNode {
    let s = |k: &str| a.get(k).cloned().unwrap_or_default();
    let b = |k: &str| a.get(k).map(|v| v == "true").unwrap_or(false);
    UiNode {
        class: s("class"),
        package: s("package"),
        text: s("text"),
        desc: s("content-desc"),
        resource_id: s("resource-id"),
        bounds: parse_bounds(&s("bounds")),
        clickable: b("clickable"),
        long_clickable: b("long-clickable"),
        checkable: b("checkable"),
        checked: b("checked"),
        enabled: a.get("enabled").map(|v| v != "false").unwrap_or(true),
        focusable: b("focusable"),
        focused: b("focused"),
        scrollable: b("scrollable"),
        selected: b("selected"),
        password: b("password"),
        children: Vec::new(),
    }
}

/// Parse a `uiautomator dump` document. Text before `<hierarchy` (for example a warning line)
/// and after `</hierarchy>` (the "UI hierarchy dumped to" line) is ignored.
pub fn parse_hierarchy(xml: &str) -> Result<Hierarchy, String> {
    let start = xml
        .find("<hierarchy")
        .ok_or_else(|| "no <hierarchy> element in the dump".to_string())?;
    let xml = &xml[start..];
    let mut h = Hierarchy::default();
    let mut stack: Vec<UiNode> = Vec::new();
    let mut i = 0;
    let bytes = xml.as_bytes();
    while i < bytes.len() {
        let Some(off) = xml[i..].find('<') else { break };
        i += off;
        // a tag ends at the first '>' outside quotes
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        while j < bytes.len() {
            let c = bytes[j];
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if c == b'"' || c == b'\'' => quote = Some(c),
                None if c == b'>' => break,
                None => {}
            }
            j += 1;
        }
        if j >= bytes.len() {
            return Err("truncated dump (a tag is not closed)".into());
        }
        let tag = &xml[i + 1..j];
        i = j + 1;
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if name.trim() == "node" {
                let done = stack.pop().ok_or("unbalanced </node>")?;
                match stack.last_mut() {
                    Some(p) => p.children.push(done),
                    None => h.roots.push(done),
                }
            } else if name.trim() == "hierarchy" {
                break;
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, body) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        match name {
            "hierarchy" => {
                h.rotation = parse_attrs(body)
                    .get("rotation")
                    .and_then(|r| r.parse().ok());
            }
            "node" => {
                let n = node_from(&parse_attrs(body));
                if self_closing {
                    match stack.last_mut() {
                        Some(p) => p.children.push(n),
                        None => h.roots.push(n),
                    }
                } else {
                    stack.push(n);
                }
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("truncated dump (a <node> is not closed)".into());
    }
    Ok(h)
}

/// The agent-facing role of a node (the macOS role names without the `AX` prefix).
pub fn role_of(n: &UiNode) -> &'static str {
    let short = n.class.rsplit(['.', '$']).next().unwrap_or("");
    let has_label = !n.text.trim().is_empty() || !n.desc.trim().is_empty();
    match short {
        "Button"
        | "ImageButton"
        | "MaterialButton"
        | "FloatingActionButton"
        | "AppCompatButton"
        | "ExtendedFloatingActionButton" => "Button",
        "ToggleButton" | "Switch" | "SwitchCompat" | "SwitchMaterial" | "MaterialSwitch" => {
            "Switch"
        }
        "CheckBox" | "AppCompatCheckBox" | "MaterialCheckBox" | "CheckedTextView" => "CheckBox",
        "RadioButton" | "AppCompatRadioButton" | "MaterialRadioButton" => "RadioButton",
        "EditText"
        | "AppCompatEditText"
        | "TextInputEditText"
        | "AutoCompleteTextView"
        | "MultiAutoCompleteTextView" => {
            if n.password {
                "SecureTextField"
            } else {
                "TextField"
            }
        }
        "Spinner" | "AppCompatSpinner" => "PopUpButton",
        "SeekBar" | "AppCompatSeekBar" | "Slider" => "Slider",
        "ProgressBar" => "ProgressIndicator",
        "WebView" => "WebArea",
        "TabView" | "Tab" => "Tab",
        "TabWidget" | "TabLayout" => "TabGroup",
        "ListView" | "RecyclerView" | "GridView" | "ExpandableListView" => "List",
        "ScrollView" | "HorizontalScrollView" | "NestedScrollView" | "ViewPager" | "ViewPager2" => {
            "ScrollArea"
        }
        "Toolbar" | "ActionBar" => "Toolbar",
        "ImageView" | "AppCompatImageView" | "ShapeableImageView" => {
            if n.clickable {
                "Button"
            } else {
                "Image"
            }
        }
        "TextView" | "AppCompatTextView" | "MaterialTextView" => {
            if n.clickable {
                "Button"
            } else {
                "StaticText"
            }
        }
        _ => {
            if n.clickable && has_label {
                "Button"
            } else if n.clickable {
                "Row"
            } else {
                "Group"
            }
        }
    }
}

fn is_interactive(n: &UiNode) -> bool {
    n.clickable || n.long_clickable || n.checkable || n.scrollable
}

fn clip(s: &str, n: usize) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = one.trim().to_string();
    if one.chars().count() <= n {
        one
    } else {
        let t: String = one.chars().take(n).collect();
        format!("{t}...")
    }
}

/// Up to four distinct texts under a clickable container, joined with ` | ` (like the macOS
/// aggregate label for rows).
fn aggregate_label(n: &UiNode, part_clip: usize) -> Option<String> {
    fn walk(
        n: &UiNode,
        depth: usize,
        part_clip: usize,
        parts: &mut Vec<String>,
        visited: &mut usize,
    ) {
        for c in &n.children {
            if parts.len() >= 4 || *visited >= 24 {
                return;
            }
            *visited += 1;
            let t = if !c.text.trim().is_empty() {
                &c.text
            } else {
                &c.desc
            };
            let t = clip(t, part_clip);
            if !t.is_empty() && !parts.contains(&t) {
                parts.push(t);
            }
            if depth < 3 {
                walk(c, depth + 1, part_clip, parts, visited);
            }
        }
    }
    let mut parts = Vec::new();
    let mut visited = 0;
    walk(n, 0, part_clip, &mut parts, &mut visited);
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" | "))
    }
}

/// What the executor remembers about a ref until the next `ui_tree`.
#[derive(Debug, Clone)]
pub struct RefEntry {
    pub rf: String,
    pub bounds: Rect,
    pub resource_id: String,
    pub class: String,
    pub role: &'static str,
    pub password: bool,
    pub focused: bool,
    pub label: String,
}

#[derive(Debug, Clone, Default)]
pub struct Rendered {
    pub text: String,
    pub count: usize,
    pub truncated: bool,
    pub refs: Vec<RefEntry>,
    /// The package of the first real window (the foreground app).
    pub package: String,
    /// The whole text of a label that was cut to fit the line (ref, text up to 400 letters). The
    /// agent reads comments from it.
    pub full: Vec<(String, String)>,
}

pub struct RenderOpts {
    pub max_depth: usize,
    pub max_nodes: usize,
    /// Display size in pixels; `(0, 0)` means unknown (no clipping).
    pub screen: (i64, i64),
}

fn flags_of(n: &UiNode) -> String {
    let mut f: Vec<&str> = Vec::new();
    if !n.enabled {
        f.push("disabled");
    }
    if n.focused {
        f.push("focused");
    }
    if n.selected {
        f.push("selected");
    }
    if n.checked {
        f.push("checked");
    } else if n.checkable {
        f.push("checkable");
    }
    if n.scrollable {
        f.push("scrollable");
    }
    if f.is_empty() {
        String::new()
    } else {
        format!(" [{}]", f.join(","))
    }
}

/// Hard stop for the walk over nested views, whatever `max_depth` says.
const RAW_DEPTH_LIMIT: usize = 120;

pub fn render(h: &Hierarchy, o: &RenderOpts) -> Rendered {
    let screen = if o.screen.0 > 0 && o.screen.1 > 0 {
        Rect {
            l: 0,
            t: 0,
            r: o.screen.0,
            b: o.screen.1,
        }
    } else {
        Rect {
            l: i64::MIN / 4,
            t: i64::MIN / 4,
            r: i64::MAX / 4,
            b: i64::MAX / 4,
        }
    };
    let mut out = Rendered::default();
    let mut lines: Vec<String> = Vec::new();
    struct W<'a> {
        o: &'a RenderOpts,
        screen: Rect,
        out: &'a mut Rendered,
        lines: &'a mut Vec<String>,
    }
    fn walk(w: &mut W, n: &UiNode, depth: usize, indent: usize) {
        if w.out.count >= w.o.max_nodes {
            w.out.truncated = true;
            return;
        }
        let vis = n.bounds.intersect(&w.screen);
        if vis.is_empty() {
            return;
        }
        if w.out.package.is_empty() && !n.package.is_empty() {
            w.out.package = n.package.clone();
        }
        let role = role_of(n);
        let mut label = clip(
            if !n.text.trim().is_empty() && role != "TextField" && role != "SecureTextField" {
                &n.text
            } else {
                &n.desc
            },
            70,
        );
        let mut full = {
            let src =
                if !n.text.trim().is_empty() && role != "TextField" && role != "SecureTextField" {
                    &n.text
                } else {
                    &n.desc
                };
            (src.trim().chars().count() > 70).then(|| clip(src, 400))
        };
        let mut value = String::new();
        if role == "TextField" && !n.text.trim().is_empty() {
            value = clip(&n.text, 50);
        }
        if label.is_empty() && value.is_empty() && matches!(role, "Row" | "Button") && n.clickable {
            if let Some(a) = aggregate_label(n, 40) {
                label = clip(&a, 70);
                full = aggregate_label(n, 160).map(|f| clip(&f, 400));
            }
        }
        let show = !label.is_empty()
            || !value.is_empty()
            || is_interactive(n)
            || role == "TextField"
            || role == "SecureTextField";
        let mut next_indent = indent;
        if show {
            let rf = format!("e{}", w.out.count + 1);
            let mut line = format!("{}{} {}", " ".repeat(indent), rf, role);
            if !label.is_empty() {
                line.push_str(&format!(" \"{label}\""));
            }
            if !value.is_empty() && value != label {
                line.push_str(&format!(" =\"{value}\""));
            }
            line.push_str(&format!(" @{},{},{},{}", vis.l, vis.t, vis.w(), vis.h()));
            line.push_str(&flags_of(n));
            w.lines.push(line);
            if let Some(f) = full.take().filter(|f| !f.is_empty()) {
                w.out.full.push((rf.clone(), f));
            }
            w.out.refs.push(RefEntry {
                rf,
                bounds: vis,
                resource_id: n.resource_id.clone(),
                class: n.class.clone(),
                role,
                password: n.password,
                focused: n.focused,
                label: label.clone(),
            });
            w.out.count += 1;
            next_indent += 1;
        }
        // `max_depth` counts the nodes that make a line (their indent), not the layout wrappers
        // in between: real apps (YouTube) nest 30 levels of unlabelled views around a button.
        if next_indent >= w.o.max_depth || depth >= RAW_DEPTH_LIMIT {
            if !n.children.is_empty() {
                w.out.truncated = true;
            }
            return;
        }
        for c in &n.children {
            walk(w, c, depth + 1, next_indent);
        }
    }
    {
        let mut w = W {
            o,
            screen,
            out: &mut out,
            lines: &mut lines,
        };
        for r in &h.roots {
            walk(&mut w, r, 0, 0);
        }
    }
    out.text = lines.join("\n");
    out
}

/// The focused editable node, if the dump has one and it is a password field.
pub fn focused_password(h: &Hierarchy) -> bool {
    fn any(n: &UiNode) -> bool {
        (n.focused && n.password) || n.children.iter().any(any)
    }
    h.roots.iter().any(any)
}

/// Short form of a resource id: `com.x:id/like_button` gives `like_button`.
pub fn short_id(id: &str) -> &str {
    id.rsplit_once('/').map(|(_, s)| s).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"WARNING: linker: something
<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.demo" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1080,2400]">
    <node index="0" text="Sign &amp; go &quot;now&quot;" resource-id="com.demo:id/go" class="android.widget.Button" package="com.demo" content-desc="" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[100,200][500,300]" />
    <node index="1" text="" resource-id="com.demo:id/like" class="android.widget.ImageView" package="com.demo" content-desc="Like" checkable="true" checked="true" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[900,1200][1060,1360]" />
    <node index="2" text="" resource-id="" class="android.view.ViewGroup" package="com.demo" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][0,0]">
      <node index="0" text="hidden" resource-id="" class="android.widget.TextView" package="com.demo" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][50,50]" />
    </node>
  </node>
</hierarchy>
UI hierarchy dumped to: /dev/tty"#;

    #[test]
    fn parses_attributes_entities_and_nesting() {
        let h = parse_hierarchy(SAMPLE).unwrap();
        assert_eq!(h.rotation, Some(0));
        assert_eq!(h.roots.len(), 1);
        let root = &h.roots[0];
        assert_eq!(root.children.len(), 3);
        assert_eq!(root.children[0].text, "Sign & go \"now\"");
        assert!(root.children[0].clickable);
        assert!(root.children[1].checked && root.children[1].checkable);
        assert_eq!(
            root.children[0].bounds,
            Rect {
                l: 100,
                t: 200,
                r: 500,
                b: 300
            }
        );
    }

    #[test]
    fn errors_are_reported() {
        assert!(parse_hierarchy("ERROR: could not get idle state.").is_err());
        assert!(parse_hierarchy("<hierarchy><node text=\"a\" bounds=\"[0,0][1,1]\">").is_err());
    }

    #[test]
    fn renders_agent_grammar_and_skips_empty_bounds() {
        let h = parse_hierarchy(SAMPLE).unwrap();
        let r = render(
            &h,
            &RenderOpts {
                max_depth: 12,
                max_nodes: 100,
                screen: (1080, 2400),
            },
        );
        let lines: Vec<&str> = r.text.lines().collect();
        assert_eq!(r.count, 2, "{}", r.text);
        assert_eq!(lines[0], "e1 Button \"Sign & go \"now\"\" @100,200,400,100");
        assert_eq!(lines[1], "e2 Button \"Like\" @900,1200,160,160 [checked]");
        assert_eq!(r.package, "com.demo");
        assert_eq!(r.refs[1].bounds.center(), (980, 1280));
        assert_eq!(short_id(&r.refs[1].resource_id), "like");
    }

    #[test]
    fn clips_to_the_screen_and_counts_truncation() {
        let h = parse_hierarchy(SAMPLE).unwrap();
        let r = render(
            &h,
            &RenderOpts {
                max_depth: 12,
                max_nodes: 100,
                screen: (600, 400),
            },
        );
        assert_eq!(r.count, 1, "the like button is off screen: {}", r.text);
        let r = render(
            &h,
            &RenderOpts {
                max_depth: 12,
                max_nodes: 1,
                screen: (1080, 2400),
            },
        );
        assert!(r.truncated);
    }

    #[test]
    fn entity_edge_cases() {
        assert_eq!(unescape("a &#65;&#x42; &unknown; &"), "a AB &unknown; &");
    }

    #[test]
    fn password_focus_detection() {
        let xml = r#"<hierarchy rotation="1"><node class="android.widget.EditText" package="p" text="" content-desc="Password" password="true" focused="true" enabled="true" bounds="[0,0][10,10]" /></hierarchy>"#;
        let h = parse_hierarchy(xml).unwrap();
        assert!(focused_password(&h));
        assert_eq!(h.rotation, Some(1));
        let r = render(
            &h,
            &RenderOpts {
                max_depth: 5,
                max_nodes: 5,
                screen: (0, 0),
            },
        );
        assert!(
            r.text
                .starts_with("e1 SecureTextField \"Password\" @0,0,10,10 [focused]"),
            "{}",
            r.text
        );
    }
}
