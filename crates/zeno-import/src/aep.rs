//! Adobe After Effects project (`.aep`) reader.
//!
//! Reads the RIFX ("Egg!") container and maps every composition to a Zenocast
//! [`Composition`]: size, frame rate, duration, layers with their in/out points, parents,
//! labels, switches, the Transform group (anchor point, position, scale, rotation,
//! opacity) with keyframes and easing, solids as rectangles and text layers with their
//! source text, size, colour and justification.
//!
//! Layout knowledge comes from the public format documentation of py-aep (MIT,
//! github.com/forticheprod/py-aep, `docs/file_format.md`) cross-checked against aep-reader
//! (MIT/Apache-2.0). This is an independent implementation.
//!
//! Not mapped (reported as warnings): shape-layer contents, footage pixels, precomps
//! (shown as empty nulls), cameras, lights, effects, masks and expressions.

use std::collections::HashMap;

use zeno_core::{Color, Easing, Keyframe, LayerId, Property, Vec2, Vec3};
use zeno_engine::{
    Composition, Fill, Layer, LayerContent, ShapeContent, ShapeGeometry, TextAlignment,
    TextContent,
};

/// Hard limits for untrusted files.
const MAX_FILE: usize = 512 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

/// A parsed project.
pub struct AepProject {
    pub compositions: Vec<AepComposition>,
    /// Things that could not be brought over, for the operator.
    pub warnings: Vec<String>,
}

/// One composition and its name.
pub struct AepComposition {
    pub name: String,
    pub composition: Composition,
}

// ---------------------------------------------------------------------------
// RIFX container
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Chunk<'a> {
    id: [u8; 4],
    /// List type for `LIST` chunks.
    list: Option<[u8; 4]>,
    data: &'a [u8],
    children: Vec<Chunk<'a>>,
}

impl<'a> Chunk<'a> {
    fn is(&self, id: &[u8; 4]) -> bool {
        &self.id == id
    }
    fn is_list(&self, ty: &[u8; 4]) -> bool {
        &self.id == b"LIST" && self.list.as_ref() == Some(ty)
    }
    fn child(&self, id: &[u8; 4]) -> Option<&Chunk<'a>> {
        self.children.iter().find(|c| c.is(id))
    }
    fn child_list(&self, ty: &[u8; 4]) -> Option<&Chunk<'a>> {
        self.children.iter().find(|c| c.is_list(ty))
    }
    /// First `Utf8` among the children (or inside a wrapper such as `tdsn`).
    fn utf8(&self) -> Option<String> {
        self.children
            .iter()
            .find(|c| c.is(b"Utf8"))
            .map(|c| String::from_utf8_lossy(c.data).into_owned())
    }
}

fn parse_chunks(data: &[u8], depth: usize) -> Result<Vec<Chunk<'_>>, String> {
    if depth > MAX_DEPTH {
        return Err("The project is nested too deeply".into());
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let id: [u8; 4] = data[i..i + 4].try_into().unwrap_or([0; 4]);
        let len = u32::from_be_bytes(data[i + 4..i + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = i + 8;
        let end = start.checked_add(len).filter(|e| *e <= data.len()).ok_or_else(|| {
            format!("Truncated chunk '{}'", String::from_utf8_lossy(&id))
        })?;
        let body = &data[start..end];
        let mut chunk = Chunk {
            id,
            list: None,
            data: body,
            children: Vec::new(),
        };
        if &id == b"LIST" && body.len() >= 4 {
            let ty: [u8; 4] = body[0..4].try_into().unwrap_or([0; 4]);
            chunk.list = Some(ty);
            chunk.data = &body[4..];
            // Text documents hold raw COS text, not chunks.
            if &ty != b"btdk" {
                chunk.children = parse_chunks(&body[4..], depth + 1)?;
            }
        } else if matches!(&id, b"tdsn" | b"fnam" | b"pdnm" | b"vfdn" | b"RCom") {
            chunk.children = parse_chunks(body, depth + 1).unwrap_or_default();
        }
        out.push(chunk);
        i = end + (len & 1);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Little readers
// ---------------------------------------------------------------------------

fn u1(d: &[u8], o: usize) -> u8 {
    d.get(o).copied().unwrap_or(0)
}
fn u2(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .unwrap_or(0)
}
fn u4(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .unwrap_or(0)
}
fn s4(d: &[u8], o: usize) -> i32 {
    u4(d, o) as i32
}
fn f4(d: &[u8], o: usize) -> f32 {
    f32::from_bits(u4(d, o))
}
fn f8(d: &[u8], o: usize) -> f64 {
    d.get(o..o + 8)
        .map(|b| f64::from_bits(u64::from_be_bytes(b.try_into().unwrap_or([0; 8]))))
        .unwrap_or(0.0)
}
fn ratio(num: f64, den: u32) -> f64 {
    if den == 0 {
        0.0
    } else {
        num / den as f64
    }
}

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Source {
    name: String,
    width: f32,
    height: f32,
    /// Solid colour (RGB 0-1) when the item is a solid.
    solid: Option<[f32; 3]>,
    is_comp: bool,
}

/// Collects every `LIST:Item` under folders, in order.
fn collect_items<'a>(c: &'a Chunk<'a>, out: &mut Vec<&'a Chunk<'a>>) {
    for ch in &c.children {
        if ch.is_list(b"Item") {
            out.push(ch);
            if let Some(sub) = ch.child_list(b"Sfdr") {
                collect_items(sub, out);
            }
        } else if ch.is_list(b"Sfdr") || ch.is_list(b"Fold") {
            collect_items(ch, out);
        }
    }
}

fn item_type_and_id(item: &Chunk) -> Option<(u16, u32)> {
    let idta = item.child(b"idta")?;
    Some((u2(idta.data, 0x00), u4(idta.data, 0x10)))
}

fn footage_source(item: &Chunk, name: String) -> Source {
    let mut s = Source {
        name,
        ..Default::default()
    };
    if let Some(pin) = item.child_list(b"Pin ") {
        if let Some(sspc) = pin.child(b"sspc") {
            s.width = u4(sspc.data, 0x1E) as f32;
            s.height = u4(sspc.data, 0x22) as f32;
        }
        // File footage with no item name is named after its file (alias record JSON).
        if s.name.is_empty() {
            if let Some(alas) = pin.child_list(b"Als2").and_then(|a| a.child(b"alas")) {
                let json = String::from_utf8_lossy(alas.data);
                if let Some(path) = serde_json::from_str::<serde_json::Value>(json.trim_end_matches('\0'))
                    .ok()
                    .and_then(|v| v.get("fullpath").and_then(|p| p.as_str()).map(str::to_string))
                {
                    s.name = path
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&path)
                        .to_string();
                }
            }
        }
        if let Some(opti) = pin.child(b"opti") {
            // Solids and placeholders keep their name in the importer record.
            let name_at = if opti.data.starts_with(b"Soli") {
                Some(0x1A)
            } else if opti.data.starts_with(&[0, 0, 0, 0]) && opti.data.len() >= 0x0A + 256 {
                Some(0x0A)
            } else {
                None
            };
            if let (true, Some(at)) = (s.name.is_empty(), name_at) {
                if let Some(raw) = opti.data.get(at..(at + 256).min(opti.data.len())) {
                    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
                    s.name = String::from_utf8_lossy(&raw[..end]).into_owned();
                }
            }
            if opti.data.starts_with(b"Soli") {
                s.solid = Some([
                    f4(opti.data, 0x0E).clamp(0.0, 1.0),
                    f4(opti.data, 0x12).clamp(0.0, 1.0),
                    f4(opti.data, 0x16).clamp(0.0, 1.0),
                ]);
            }
        }
    }
    s
}

// ---------------------------------------------------------------------------
// Property groups
// ---------------------------------------------------------------------------

/// Match-name → body chunks of a `tdgp` group (body = the chunks up to the next `tdmn`).
fn group_entries<'a>(group: &'a Chunk<'a>) -> Vec<(String, Vec<&'a Chunk<'a>>)> {
    let mut out: Vec<(String, Vec<&Chunk>)> = Vec::new();
    for ch in &group.children {
        if ch.is(b"tdmn") {
            let name = String::from_utf8_lossy(ch.data)
                .trim_end_matches('\0')
                .to_string();
            if name == "ADBE Group End" {
                break;
            }
            out.push((name, Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(ch);
        }
    }
    out
}

fn find_group<'a>(group: &'a Chunk<'a>, name: &str) -> Option<&'a Chunk<'a>> {
    group_entries(group)
        .into_iter()
        .find(|(n, _)| n == name)
        .and_then(|(_, body)| body.into_iter().find(|c| c.is_list(b"tdgp")))
}

fn find_stream<'a>(group: &'a Chunk<'a>, name: &str) -> Option<&'a Chunk<'a>> {
    group_entries(group)
        .into_iter()
        .find(|(n, _)| n == name)
        .and_then(|(_, body)| body.into_iter().find(|c| c.is_list(b"tdbs")))
}

/// A decoded keyframe of a numeric stream (values in stored units).
#[derive(Debug, Clone)]
struct RawKey {
    ticks: i32,
    in_interp: u8,
    out_interp: u8,
    value: Vec<f64>,
    in_speed: f64,
    in_influence: f64,
    out_speed: f64,
    out_influence: f64,
}

/// A decoded numeric stream.
#[derive(Debug, Clone, Default)]
struct Stream {
    value: Option<Vec<f64>>,
    keys: Vec<RawKey>,
    time_base: u32,
    /// `tdsb` bit 11 on Position: dimensions are separated.
    separated: bool,
}

fn read_stream(tdbs: &Chunk) -> Stream {
    let mut s = Stream::default();
    if let Some(tdsb) = tdbs.child(b"tdsb") {
        s.separated = u4(tdsb.data, 0) & 0x800 != 0;
    }
    let Some(tdb4) = tdbs.child(b"tdb4") else {
        return s;
    };
    let dims = (u2(tdb4.data, 0x02) as usize).clamp(1, 4);
    let flags = u2(tdb4.data, 0x04);
    let single_ease = flags & 0x02 != 0;
    s.time_base = u4(tdb4.data, 0x0C);
    let animated = u1(tdb4.data, 0x44) == 1;
    if !animated {
        if let Some(cdat) = tdbs.child(b"cdat") {
            if cdat.data.len() >= dims * 8 {
                s.value = Some((0..dims).map(|i| f8(cdat.data, i * 8)).collect());
            }
        }
        return s;
    }
    let Some(list) = tdbs.child_list(b"list") else {
        return s;
    };
    let (Some(lhd3), Some(ldat)) = (list.child(b"lhd3"), list.child(b"ldat")) else {
        return s;
    };
    let count = u4(lhd3.data, 0x08) as usize;
    let size = u4(lhd3.data, 0x10) as usize;
    if size < 8 || count.saturating_mul(size) > ldat.data.len() {
        return s;
    }
    for k in 0..count.min(100_000) {
        let d = &ldat.data[k * size..(k + 1) * size];
        let mut key = RawKey {
            ticks: s4(d, 0),
            in_interp: u1(d, 4),
            out_interp: u1(d, 5),
            value: Vec::new(),
            in_speed: 0.0,
            in_influence: 1.0 / 3.0,
            out_speed: 0.0,
            out_influence: 1.0 / 3.0,
        };
        if single_ease {
            // Spatial / colour layout: one ease for the whole value, then the value block.
            key.in_speed = f8(d, 0x18);
            key.in_influence = f8(d, 0x20);
            key.out_speed = f8(d, 0x28);
            key.out_influence = f8(d, 0x30);
            key.value = (0..dims.min(3)).map(|i| f8(d, 0x38 + i * 8)).collect();
        } else {
            let at = |block: usize, i: usize| f8(d, 8 + (block * dims + i) * 8);
            key.value = (0..dims).map(|i| at(0, i)).collect();
            key.in_speed = at(1, 0);
            key.in_influence = at(2, 0);
            key.out_speed = at(3, 0);
            key.out_influence = at(4, 0);
        }
        s.keys.push(key);
    }
    s
}

/// Easing for the segment from `a` to `b` (A's out type, B's in type), as a cubic-bezier over
/// normalised time and value.
fn segment_easing(a: &RawKey, b: &RawKey, dt: f64, dv: f64) -> Easing {
    const HOLD: u8 = 3;
    const LINEAR: u8 = 1;
    if a.out_interp == HOLD {
        return Easing::Hold;
    }
    if a.out_interp == LINEAR && b.in_interp == LINEAR {
        return Easing::Linear;
    }
    let ox = if a.out_interp == LINEAR {
        1.0 / 3.0
    } else {
        a.out_influence.clamp(0.0, 1.0)
    };
    let ix = if b.in_interp == LINEAR {
        1.0 / 3.0
    } else {
        b.in_influence.clamp(0.0, 1.0)
    };
    // Slopes in normalised units: speed * dt / dv (linear segments run at slope 1).
    let norm = |speed: f64, interp: u8| {
        if interp == LINEAR || dv.abs() < 1e-9 {
            1.0
        } else {
            speed * dt / dv
        }
    };
    let so = norm(a.out_speed, a.out_interp);
    let si = norm(b.in_speed, b.in_interp);
    Easing::CubicBezier {
        control_1_x: ox.max(0.0001) as f32,
        control_1_y: (ox * so) as f32,
        control_2_x: (1.0 - ix).min(0.9999) as f32,
        control_2_y: (1.0 - ix * si) as f32,
    }
}

/// Builds a property from a stream. `map` converts a stored value to ours; `time` converts
/// keyframe ticks to composition seconds.
fn to_property<T: Clone>(
    s: &Stream,
    default: T,
    map: impl Fn(&[f64]) -> T,
    time: impl Fn(i32, u32) -> f64,
    magnitude: impl Fn(&[f64], &[f64]) -> f64,
) -> Property<T> {
    if s.keys.is_empty() {
        return Property::constant(s.value.as_deref().map(&map).unwrap_or(default));
    }
    let n = s.keys.len();
    let kfs = (0..n)
        .map(|i| {
            let k = &s.keys[i];
            let t = time(k.ticks, s.time_base);
            let easing = if i + 1 < n {
                let nk = &s.keys[i + 1];
                let dt = time(nk.ticks, s.time_base) - t;
                segment_easing(k, nk, dt, magnitude(&k.value, &nk.value))
            } else {
                Easing::Linear
            };
            Keyframe::new(t, map(&k.value), easing)
        })
        .collect();
    Property::keyframes(kfs)
}

fn vec_mag(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (y - x) * (y - x))
        .sum::<f64>()
        .sqrt()
}

fn scalar_mag(a: &[f64], b: &[f64]) -> f64 {
    b.first().copied().unwrap_or(0.0) - a.first().copied().unwrap_or(0.0)
}

fn v3(v: &[f64]) -> Vec3 {
    Vec3::new(
        v.first().copied().unwrap_or(0.0) as f32,
        v.get(1).copied().unwrap_or(0.0) as f32,
        v.get(2).copied().unwrap_or(0.0) as f32,
    )
}

// ---------------------------------------------------------------------------
// Text (COS)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Cos {
    Dict(HashMap<String, Cos>),
    Array(Vec<Cos>),
    Num(f64),
    Str(Vec<u8>),
    Name(String),
    Bool,
    Null,
}

impl Cos {
    fn get(&self, key: &str) -> Option<&Cos> {
        match self {
            Cos::Dict(m) => m.get(key),
            Cos::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i)),
            _ => None,
        }
    }
    fn path(&self, p: &[&str]) -> Option<&Cos> {
        p.iter().try_fold(self, |c, k| c.get(k))
    }
    fn num(&self) -> Option<f64> {
        match self {
            Cos::Num(n) => Some(*n),
            _ => None,
        }
    }
}

struct CosParser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> CosParser<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == 0) {
            self.i += 1;
        }
    }
    fn value(&mut self) -> Option<Cos> {
        self.ws();
        self.depth += 1;
        if self.depth > 200 {
            return None;
        }
        let c = *self.s.get(self.i)?;
        let v = match c {
            b'<' if self.s.get(self.i + 1) == Some(&b'<') => {
                self.i += 2;
                Cos::Dict(self.entries(true)?)
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.s.get(self.i) == Some(&b']') {
                        self.i += 1;
                        break;
                    }
                    if self.i >= self.s.len() {
                        return None;
                    }
                    a.push(self.value()?);
                }
                Cos::Array(a)
            }
            b'(' => {
                self.i += 1;
                let mut out = Vec::new();
                let mut level = 1;
                while self.i < self.s.len() {
                    let b = self.s[self.i];
                    self.i += 1;
                    match b {
                        b'\\' => {
                            if let Some(&n) = self.s.get(self.i) {
                                out.push(n);
                                self.i += 1;
                            }
                        }
                        b'(' => {
                            level += 1;
                            out.push(b);
                        }
                        b')' => {
                            level -= 1;
                            if level == 0 {
                                break;
                            }
                            out.push(b);
                        }
                        _ => out.push(b),
                    }
                }
                Cos::Str(out)
            }
            b'/' => {
                self.i += 1;
                let start = self.i;
                while self.i < self.s.len()
                    && !self.s[self.i].is_ascii_whitespace()
                    && !b"/<>[]()".contains(&self.s[self.i])
                {
                    self.i += 1;
                }
                Cos::Name(String::from_utf8_lossy(&self.s[start..self.i]).into_owned())
            }
            _ => {
                let start = self.i;
                while self.i < self.s.len()
                    && !self.s[self.i].is_ascii_whitespace()
                    && !b"/<>[]()".contains(&self.s[self.i])
                {
                    self.i += 1;
                }
                let tok = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                if self.i == start {
                    self.i += 1; // skip an unexpected byte
                    Cos::Null
                } else {
                    match tok {
                        "true" | "false" => Cos::Bool,
                        _ => tok.parse::<f64>().map(Cos::Num).unwrap_or(Cos::Null),
                    }
                }
            }
        };
        self.depth -= 1;
        Some(v)
    }
    /// Dictionary entries `/key value ...` until `>>` (or the end when `closed` is false).
    fn entries(&mut self, closed: bool) -> Option<HashMap<String, Cos>> {
        let mut m = HashMap::new();
        loop {
            self.ws();
            if self.i >= self.s.len() {
                return if closed { None } else { Some(m) };
            }
            if self.s[self.i] == b'>' && self.s.get(self.i + 1) == Some(&b'>') {
                self.i += 2;
                return Some(m);
            }
            let Cos::Name(k) = self.value()? else {
                return Some(m);
            };
            let v = self.value()?;
            m.insert(k, v);
        }
    }
}

fn parse_cos(data: &[u8]) -> Option<Cos> {
    let mut p = CosParser {
        s: data,
        i: 0,
        depth: 0,
    };
    p.ws();
    if data.get(p.i) == Some(&b'<') && data.get(p.i + 1) == Some(&b'<') {
        p.value()
    } else {
        p.entries(false).map(Cos::Dict)
    }
}

fn decode_text(bytes: &[u8]) -> String {
    let s = if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    let s = s.strip_suffix('\r').unwrap_or(&s);
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\u{3}', "\n")
}

/// One text document: text, size, colour, justification, font PostScript name.
struct TextDoc {
    text: String,
    size: Option<f32>,
    color: Option<Color>,
    align: TextAlignment,
    font: Option<String>,
}

fn text_docs(btdk: &Chunk) -> Vec<TextDoc> {
    let Some(root) = parse_cos(btdk.data) else {
        return Vec::new();
    };
    let fonts: Vec<String> = match root.path(&["0", "1", "0"]) {
        Some(Cos::Array(a)) => a
            .iter()
            .map(|f| match f.path(&["0", "0"]) {
                Some(Cos::Str(s)) => decode_text(s),
                _ => String::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let Some(Cos::Array(docs)) = root.path(&["1", "1"]) else {
        return Vec::new();
    };
    docs.iter()
        .map(|d| {
            let text = match d.path(&["0", "0"]) {
                Some(Cos::Str(s)) => decode_text(s),
                _ => String::new(),
            };
            let style = d.path(&["0", "6", "0", "0", "0", "0", "6"]);
            let size = style.and_then(|s| s.get("1")).and_then(Cos::num).map(|v| v as f32);
            let color = style
                .and_then(|s| s.path(&["53", "0", "1"]))
                .and_then(|c| match c {
                    Cos::Array(a) if a.len() >= 4 => Some(Color::rgba(
                        a[1].num().unwrap_or(1.0) as f32,
                        a[2].num().unwrap_or(1.0) as f32,
                        a[3].num().unwrap_or(1.0) as f32,
                        a[0].num().unwrap_or(1.0) as f32,
                    )),
                    _ => None,
                });
            let font = style
                .and_then(|s| s.get("0"))
                .and_then(Cos::num)
                .and_then(|i| fonts.get(i as usize).cloned());
            let align = match d
                .path(&["0", "5", "0", "0", "0", "0", "5", "0"])
                .and_then(Cos::num)
                .map(|v| v as i64)
            {
                Some(1) => TextAlignment::Right,
                Some(2) => TextAlignment::Center,
                _ => TextAlignment::Left,
            };
            TextDoc {
                text,
                size,
                color,
                align,
                font,
            }
        })
        .collect()
}

/// Bundled face closest to a PostScript font name.
fn family_for(ps: Option<&str>) -> String {
    let n = ps.unwrap_or("").to_ascii_lowercase();
    if n.contains("black") || n.contains("heavy") {
        "Inter Display Black"
    } else if n.contains("bold") {
        "Inter Display Bold"
    } else if n.contains("semibold") || n.contains("demi") {
        "Inter SemiBold"
    } else if n.contains("medium") {
        "Inter Medium"
    } else {
        "Inter"
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// Compositions and layers
// ---------------------------------------------------------------------------

/// Reads a whole project.
pub fn import_project(bytes: &[u8]) -> Result<AepProject, String> {
    if bytes.len() > MAX_FILE {
        return Err("The file is too large".into());
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFX" || &bytes[8..12] != b"Egg!" {
        return Err("Not an After Effects project (.aep)".into());
    }
    let body_len = (u4(bytes, 4) as usize).min(bytes.len() - 8);
    let root = parse_chunks(&bytes[12..8 + body_len], 0)?;
    let fold = root
        .iter()
        .find(|c| c.is_list(b"Fold"))
        .ok_or("The project has no item folder")?;
    let mut items = Vec::new();
    collect_items(fold, &mut items);

    // Pass 1: names and sizes of every item, for layer sources.
    let mut sources: HashMap<u32, Source> = HashMap::new();
    for item in &items {
        let Some((ty, id)) = item_type_and_id(item) else { continue };
        let name = item.utf8().unwrap_or_default();
        match ty {
            4 => {
                let cdta = item.child(b"cdta");
                sources.insert(
                    id,
                    Source {
                        name,
                        width: cdta.map(|c| u2(c.data, 0x8C) as f32).unwrap_or(0.0),
                        height: cdta.map(|c| u2(c.data, 0x8E) as f32).unwrap_or(0.0),
                        solid: None,
                        is_comp: true,
                    },
                );
            }
            7 => {
                sources.insert(id, footage_source(item, name));
            }
            _ => {}
        }
    }

    let mut warnings = Vec::new();
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    let mut compositions = Vec::new();
    for item in &items {
        let Some((4, _)) = item_type_and_id(item) else { continue };
        let name = item.utf8().unwrap_or_else(|| "Comp".into());
        let Some(cdta) = item.child(b"cdta") else { continue };
        let d = cdta.data;
        let fps = ratio(u4(d, 0x08) as f64, u4(d, 0x04)).clamp(1.0, 240.0) as f32;
        let duration = ratio(u4(d, 0x2C) as f64, u4(d, 0x30)).clamp(0.04, 24.0 * 3600.0);
        let width = (u2(d, 0x8C) as u32).clamp(1, 16384);
        let height = (u2(d, 0x8E) as u32).clamp(1, 16384);
        let mut comp = Composition::new(width, height, fps, duration);

        // Layers are stored top (index 1) first; ours are bottom-to-top.
        let layr: Vec<&Chunk> = item.children.iter().filter(|c| c.is_list(b"Layr")).collect();
        let mut ids: HashMap<u32, LayerId> = HashMap::new();
        let mut parents: Vec<(LayerId, u32)> = Vec::new();
        let mut layers = Vec::new();
        for l in &layr {
            if let Some(layer) = read_layer(l, &comp, &sources, &mut ids, &mut parents, &mut counts) {
                layers.push(layer);
            }
        }
        for (child, pid) in parents {
            if let (Some(p), Some(layer)) = (ids.get(&pid), layers.iter_mut().find(|l: &&mut Layer| l.id == child)) {
                layer.parent = Some(*p);
            }
        }
        layers.reverse();
        comp.layers = layers;
        compositions.push(AepComposition {
            name,
            composition: comp,
        });
    }

    for (what, n) in counts {
        warnings.push(format!("{n} {what}"));
    }
    warnings.sort();
    Ok(AepProject {
        compositions,
        warnings,
    })
}

fn read_layer(
    l: &Chunk,
    comp: &Composition,
    sources: &HashMap<u32, Source>,
    ids: &mut HashMap<u32, LayerId>,
    parents: &mut Vec<(LayerId, u32)>,
    counts: &mut HashMap<&'static str, usize>,
) -> Option<Layer> {
    let ldta = l.child(b"ldta")?;
    let d = ldta.data;
    let ae_id = u4(d, 0x00);
    let stretch = {
        let den = u4(d, 0x6C);
        let s = ratio(s4(d, 0x08) as f64, den);
        if s == 0.0 { 1.0 } else { s }
    };
    let start = ratio(s4(d, 0x0C) as f64, u4(d, 0x10));
    let t_in = start + ratio(s4(d, 0x14) as f64, u4(d, 0x18)) * stretch;
    let t_out = start + ratio(s4(d, 0x1C) as f64, u4(d, 0x20)) * stretch;
    let flags_b = u1(d, 0x26);
    let flags_c = u1(d, 0x27);
    let kind = u1(d, 0x83);
    let source = sources.get(&u4(d, 0x28));
    let mut name = l.utf8().unwrap_or_default();
    if name.is_empty() {
        name = source.map(|s| s.name.clone()).unwrap_or_else(|| "Layer".into());
    }

    let root = l.child_list(b"tdgp");
    let (content, src_size) = match kind {
        3 => {
            let docs = root
                .and_then(|r| find_group(r, "ADBE Text Properties"))
                .and_then(|g| {
                    group_entries(g)
                        .into_iter()
                        .find(|(n, _)| n == "ADBE Text Document")
                        .and_then(|(_, body)| body.into_iter().find(|c| c.is_list(b"btds")))
                })
                .and_then(|btds| btds.child_list(b"btdk"))
                .map(text_docs)
                .unwrap_or_default();
            let first = docs.first();
            let mut tc = TextContent {
                font_family: family_for(first.and_then(|d| d.font.as_deref())),
                ..TextContent::default()
            };
            if let Some(d) = first {
                if let Some(s) = d.size {
                    tc.font_size = Property::constant(s.clamp(1.0, 1000.0));
                }
                if let Some(c) = d.color {
                    tc.color = Property::constant(c);
                }
                tc.alignment = d.align;
            }
            // Animated source text: one document per hold keyframe.
            let text_keys = root
                .and_then(|r| find_group(r, "ADBE Text Properties"))
                .and_then(|g| {
                    group_entries(g)
                        .into_iter()
                        .find(|(n, _)| n == "ADBE Text Document")
                        .and_then(|(_, body)| body.into_iter().find(|c| c.is_list(b"btds")))
                })
                .and_then(|btds| btds.child_list(b"tdbs"))
                .map(read_stream_times)
                .unwrap_or_default();
            tc.text = if text_keys.len() > 1 && text_keys.len() <= docs.len() {
                Property::keyframes(
                    text_keys
                        .iter()
                        .zip(&docs)
                        .map(|((ticks, base), doc)| {
                            Keyframe::new(
                                start + ratio(*ticks as f64, *base) * stretch,
                                doc.text.clone(),
                                Easing::Hold,
                            )
                        })
                        .collect(),
                )
            } else {
                Property::constant(first.map(|d| d.text.clone()).unwrap_or_default())
            };
            (LayerContent::Text(tc), None)
        }
        4 => {
            *counts.entry("shape layers imported without their shapes").or_default() += 1;
            (LayerContent::Null, None)
        }
        1 | 2 => {
            *counts.entry("cameras or lights skipped").or_default() += 1;
            return None;
        }
        _ => match source {
            Some(s) if s.solid.is_some() && flags_b & 0x80 == 0 => {
                let [r, g, b] = s.solid.unwrap_or([0.5; 3]);
                (
                    LayerContent::Shape(ShapeContent {
                        geometry: ShapeGeometry::Rectangle {
                            size: Property::constant(Vec2::new(s.width, s.height)),
                        },
                        fill: Some(Fill::Solid(Property::constant(Color::rgba(r, g, b, 1.0)))),
                        stroke: None,
                    }),
                    Some((s.width, s.height)),
                )
            }
            Some(s) if flags_b & 0x80 == 0 => {
                *counts
                    .entry(if s.is_comp {
                        "precomps shown as empty nulls"
                    } else {
                        "footage layers shown as empty nulls (media is not embedded in .aep)"
                    })
                    .or_default() += 1;
                (LayerContent::Null, Some((s.width, s.height)))
            }
            _ => (LayerContent::Null, None),
        },
    };

    let id = LayerId::new();
    ids.insert(ae_id, id);
    let parent = u4(d, 0x84);
    if parent != 0 {
        parents.push((id, parent));
    }
    let mut layer = Layer::new(id, name, content);
    layer.in_point_seconds = t_in.min(t_out);
    layer.out_point_seconds = t_out.max(t_in);
    layer.is_3d = flags_b & 0x04 != 0;
    layer.visible = flags_c & 0x01 != 0;
    layer.locked = flags_c & 0x20 != 0;
    layer.label = u1(d, 0x3D).min(16);

    // Transform group.
    let time = |ticks: i32, base: u32| start + ratio(ticks as f64, base) * stretch;
    let center = Vec3::new(comp.width as f32 / 2.0, comp.height as f32 / 2.0, 0.0);
    let anchor_default = src_size
        .map(|(w, h)| Vec3::new(w / 2.0, h / 2.0, 0.0))
        .unwrap_or(Vec3::ZERO);
    if let Some(tg) = root.and_then(|r| find_group(r, "ADBE Transform Group")) {
        let stream = |n: &str| find_stream(tg, n).map(read_stream);
        let t = &mut layer.transform;
        t.anchor_point = stream("ADBE Anchor Point")
            .map(|s| to_property(&s, anchor_default, v3, time, vec_mag))
            .unwrap_or(Property::constant(anchor_default));
        let pos = stream("ADBE Position");
        // Separated dimensions are flagged on Position (the X/Y streams also exist, as hidden
        // followers, on layers that are not separated).
        let separated = pos.as_ref().is_some_and(|p| p.separated);
        t.position = match pos {
            _ if separated => {
                // Separated dimensions: X and Y streams (keyframes merged on X's times).
                let x = stream("ADBE Position_0").unwrap_or_default();
                let y = stream("ADBE Position_1").unwrap_or_default();
                let xp = to_property(&x, center.x, |v| v[0] as f32, time, scalar_mag);
                let yp = to_property(&y, center.y, |v| v[0] as f32, time, scalar_mag);
                merge_xy(xp, yp)
            }
            Some(p) => to_property(&p, center, v3, time, vec_mag),
            None => Property::constant(center),
        };
        t.scale_percent = stream("ADBE Scale")
            .map(|s| to_property(&s, Vec3::splat(100.0), |v| v3(v) * 100.0, time, vec_mag))
            .unwrap_or(Property::constant(Vec3::splat(100.0)));
        let rz = stream("ADBE Rotate Z").unwrap_or_default();
        t.rotation_degrees = if layer.is_3d {
            let rx = stream("ADBE Rotate X").unwrap_or_default();
            let ry = stream("ADBE Rotate Y").unwrap_or_default();
            let x = to_property(&rx, 0.0, |v| v[0] as f32, time, scalar_mag).fallback_value().to_owned();
            let y = to_property(&ry, 0.0, |v| v[0] as f32, time, scalar_mag).fallback_value().to_owned();
            map_prop(to_property(&rz, 0.0, |v| v[0] as f32, time, scalar_mag), move |z| Vec3::new(x, y, z))
        } else {
            map_prop(to_property(&rz, 0.0, |v| v[0] as f32, time, scalar_mag), |z| Vec3::new(0.0, 0.0, z))
        };
        t.opacity_percent = stream("ADBE Opacity")
            .map(|s| to_property(&s, 100.0, |v| v[0] as f32 * 100.0, time, scalar_mag))
            .unwrap_or(Property::constant(100.0));
    } else {
        layer.transform.position = Property::constant(center);
        layer.transform.anchor_point = Property::constant(anchor_default);
    }

    // Text layers: AE's (0,0) is the baseline at the justification point; ours is the
    // top-left of the padded text block. Shift the anchor so the text lands where AE puts it.
    if let LayerContent::Text(tc) = &layer.content {
        let style = zeno_engine::render::text_raster::style_for(tc);
        let map = zeno_engine::render::fonts::caret_map_block(tc.text.fallback_value(), &style);
        if let Some(line) = map.lines.first() {
            let (x0, x1) = (line.xs[0], line.xs[line.xs.len() - 1]);
            let ox = match tc.alignment {
                TextAlignment::Center => (x0 + x1) / 2.0,
                TextAlignment::Right => x1,
                _ => x0,
            };
            let oy = line.top + line.height * 0.78;
            let off = Vec3::new(ox, oy, 0.0);
            layer.transform.anchor_point = map_prop(layer.transform.anchor_point.clone(), move |a| a + off);
        }
    }
    Some(layer)
}

/// Keyframe tick times of a stream (used for source-text documents).
fn read_stream_times(tdbs: &Chunk) -> Vec<(i32, u32)> {
    let s = read_stream(tdbs);
    // Text keyframes are 16-byte items without values: read the times directly.
    let Some(tdb4) = tdbs.child(b"tdb4") else { return Vec::new() };
    let base = u4(tdb4.data, 0x0C);
    if !s.keys.is_empty() {
        return s.keys.iter().map(|k| (k.ticks, base)).collect();
    }
    let Some(list) = tdbs.child_list(b"list") else { return Vec::new() };
    let (Some(lhd3), Some(ldat)) = (list.child(b"lhd3"), list.child(b"ldat")) else {
        return Vec::new();
    };
    let (count, size) = (u4(lhd3.data, 0x08) as usize, u4(lhd3.data, 0x10) as usize);
    if size < 4 || count.saturating_mul(size) > ldat.data.len() {
        return Vec::new();
    }
    (0..count).map(|k| (s4(ldat.data, k * size), base)).collect()
}

fn map_prop<A: Clone, B: Clone>(p: Property<A>, f: impl Fn(A) -> B) -> Property<B> {
    match p {
        Property::Keyframes(k) => Property::keyframes(
            k.into_iter()
                .map(|k| Keyframe::new(k.time_seconds, f(k.value), k.easing_to_next))
                .collect(),
        ),
        other => Property::constant(f(other.fallback_value().clone())),
    }
}

/// Combines separated X and Y position properties into one.
fn merge_xy(x: Property<f32>, y: Property<f32>) -> Property<Vec3> {
    let mut times: Vec<(f64, Easing)> = x
        .as_keyframes()
        .iter()
        .chain(y.as_keyframes())
        .map(|k| (k.time_seconds, k.easing_to_next.clone()))
        .collect();
    if times.is_empty() {
        return Property::constant(Vec3::new(*x.fallback_value(), *y.fallback_value(), 0.0));
    }
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    times.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
    Property::keyframes(
        times
            .into_iter()
            .map(|(t, e)| Keyframe::new(t, Vec3::new(x.evaluate_at(t), y.evaluate_at(t), 0.0), e))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_aep() {
        assert!(import_project(b"hello").is_err());
        assert!(import_project(b"RIFX\0\0\0\x04Egg!").is_err());
    }

    #[test]
    fn chunk_parser_handles_padding_and_lists() {
        // LIST:Fold { Utf8 "abc" (odd → pad) , idta }
        let mut body = b"Fold".to_vec();
        body.extend(b"Utf8\0\0\0\x03abc\0");
        body.extend(b"idta\0\0\0\x02\x00\x04");
        let mut data = b"LIST".to_vec();
        data.extend((body.len() as u32).to_be_bytes());
        data.extend(&body);
        let chunks = parse_chunks(&data, 0).unwrap();
        assert!(chunks[0].is_list(b"Fold"));
        assert_eq!(chunks[0].children.len(), 2);
        assert_eq!(chunks[0].utf8().as_deref(), Some("abc"));
    }

    #[test]
    fn cos_text_documents() {
        let mut doc = b" /0 << /1 << /0 [ << /0 << /0 (MyFont-Bold) >> >> ] >> >> /1 << /1 [ << /0 << /0 (".to_vec();
        doc.extend([0xFE, 0xFF, 0, b'H', 0, b'i', 0, b'\r']);
        doc.extend(b") /6 << /0 [ << /0 << /0 << /0 () /5 0 /6 << /0 0 /1 72.0 /53 << /99 /SimplePaint /0 << /0 1 /1 [ 1 1 0 0 ] >> >> >> >> >> /1 3 >> ] >> >> >> ] >>");
        let chunk = Chunk {
            id: *b"LIST",
            list: Some(*b"btdk"),
            data: &doc,
            children: Vec::new(),
        };
        let docs = text_docs(&chunk);
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].text, "Hi");
        assert_eq!(docs[0].size, Some(72.0));
        assert_eq!(docs[0].font.as_deref(), Some("MyFont-Bold"));
        let c = docs[0].color.unwrap();
        assert!((c.r - 1.0).abs() < 1e-6 && c.g.abs() < 1e-6);
    }

    #[test]
    fn easing_from_ae_influence() {
        let k = |interp: u8| RawKey {
            ticks: 0,
            in_interp: interp,
            out_interp: interp,
            value: vec![0.0],
            in_speed: 0.0,
            in_influence: 0.75,
            out_speed: 0.0,
            out_influence: 0.75,
        };
        assert_eq!(segment_easing(&k(1), &k(1), 1.0, 1.0), Easing::Linear);
        assert_eq!(segment_easing(&k(3), &k(1), 1.0, 1.0), Easing::Hold);
        match segment_easing(&k(2), &k(2), 1.0, 1.0) {
            Easing::CubicBezier {
                control_1_x,
                control_1_y,
                control_2_x,
                control_2_y,
            } => {
                assert!((control_1_x - 0.75).abs() < 1e-6 && control_1_y.abs() < 1e-6);
                assert!((control_2_x - 0.25).abs() < 1e-6 && (control_2_y - 1.0).abs() < 1e-6);
            }
            e => panic!("{e:?}"),
        }
    }
}
