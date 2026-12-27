//! What is written in Word and Excel files, without Word or Excel.
use crate::sys;
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::Storage::IndexServer::*;
use windows::Win32::System::Com::*;

/// The most to unpack of one part; the beginning is all that will be seen.
const MOST: usize = 24 << 20;
const ROWS: usize = 200;
const COLS: usize = 26;

/// A paragraph, and whether it is a heading.
pub type Para = (String, bool);
/// What a cell says, and whether it is a number.
pub type Cell = (String, bool);
pub struct Sheet {
    pub name: String,
    pub sheets: usize,
    pub rows: Vec<Vec<Cell>>,
}

struct Zip(Vec<u8>);
impl Zip {
    fn open(path: &str) -> Option<Zip> {
        let len = std::fs::metadata(path).ok()?.len();
        (len < 200 << 20).then(|| std::fs::read(path).ok().map(Zip)).flatten()
    }
    fn n(&self, at: usize, bytes: usize) -> Option<usize> {
        Some(self.0.get(at..at.checked_add(bytes)?)?.iter().rev().fold(0, |n, b| n << 8 | *b as usize))
    }
    fn part(&self, name: &str) -> Option<String> {
        let b = &self.0;
        let end = (b.len().saturating_sub(66000)..b.len().checked_sub(21)?).rev().find(|i| b[*i..].starts_with(b"PK\x05\x06"))?;
        let mut at = self.n(end + 16, 4)?;
        for _ in 0..self.n(end + 10, 2)? {
            if !b.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let (how, size, long) = (self.n(at + 10, 2)?, self.n(at + 20, 4)?, self.n(at + 28, 2)?);
            if b.get(at + 46..at + 46 + long)?.eq_ignore_ascii_case(name.as_bytes()) {
                let from = self.n(at + 42, 4)?;
                let from = from + 30 + self.n(from + 26, 2)? + self.n(from + 28, 2)?;
                let raw = b.get(from..from.checked_add(size)?)?;
                let out = match how {
                    0 => raw[..raw.len().min(MOST)].to_vec(),
                    8 => match miniz_oxide::inflate::decompress_to_vec_with_limit(raw, MOST) {
                        Ok(v) => v,
                        Err(e) if e.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput => e.output,
                        Err(_) => return None,
                    },
                    _ => return None,
                };
                return Some(String::from_utf8_lossy(&out).into_owned());
            }
            at += 46 + long + self.n(at + 30, 2)? + self.n(at + 32, 2)?;
        }
        None
    }
}

/// Each tag of some XML, without its brackets, and the text that follows it.
fn tags(x: &str) -> impl Iterator<Item = (&str, &str)> {
    x.split('<').skip(1).filter_map(|t| t.split_once('>'))
}
/// The name of a tag, without its namespace.
fn name(t: &str) -> &str {
    let n = t.split([' ', '\t', '\r', '\n']).next().unwrap_or("").trim_end_matches('/');
    match (n.strip_prefix('/'), n.rsplit_once(':')) {
        (Some(r), None) => &n[..r.len() + 1],
        (_, Some((_, l))) if !n.starts_with('/') => l,
        _ => n,
    }
}
fn closes(t: &str, what: &str) -> bool {
    t.strip_prefix('/').is_some_and(|t| name(t) == what)
}
fn attr<'a>(t: &'a str, what: &str) -> Option<&'a str> {
    let mut rest = t;
    loop {
        let i = rest.find(what)?;
        let before = rest[..i].chars().last();
        let after = &rest[i + what.len()..];
        if before.is_some_and(|c| c.is_whitespace()) {
            if let Some(v) = after.strip_prefix("=\"") {
                return v.split('"').next();
            }
        }
        rest = after;
    }
}
fn plain(s: &str) -> String {
    if !s.contains('&') {
        return s.into();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let end = rest.find(';').unwrap_or(0);
        let c = match &rest[..end] {
            "&amp" => Some('&'),
            "&lt" => Some('<'),
            "&gt" => Some('>'),
            "&quot" => Some('"'),
            "&apos" => Some('\''),
            e => e.strip_prefix("&#").and_then(|n| n.strip_prefix('x').map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())).and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

pub fn word(path: &str) -> Option<Vec<Para>> {
    words(&Zip::open(path)?.part("word/document.xml")?)
}
fn words(x: &str) -> Option<Vec<Para>> {
    let mut out: Vec<Para> = vec![];
    let (mut line, mut head, mut deep, mut cells) = (String::new(), false, 0, 0);
    for (t, text) in tags(x) {
        match name(t) {
            "t" => line += &plain(text),
            "tab" if !t.contains("w:val") => line.push_str("    "),
            "br" | "cr" => {
                out.push((std::mem::take(&mut line), head));
            }
            "pStyle" => head = attr(t, "w:val").is_some_and(|v| v.starts_with("Heading") || v == "Title"),
            "numPr" => line.insert_str(0, "•  "),
            "tbl" => deep += 1,
            "tc" => {
                if cells > 0 {
                    line.push_str("   |   ");
                }
                cells += 1;
            }
            _ if closes(t, "tbl") => deep -= 1,
            _ if closes(t, "p") && deep > 0 => line.push(' '),
            _ if closes(t, "p") || closes(t, "tr") => {
                out.push((line.trim_end().into(), head));
                line.clear();
                (head, cells) = (false, 0);
            }
            _ => {}
        }
        if out.len() >= 400 {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    General,
    Date,
    Time,
    /// Digits after the point, whether thousands are set apart, whether it is a percentage.
    Fixed(usize, bool, bool),
}
fn form(id: u32, own: &HashMap<u32, String>) -> Form {
    let code = match (own.get(&id), id) {
        (Some(c), _) => c.as_str(),
        (_, 1) => "0",
        (_, 2) => "0.00",
        (_, 3 | 37 | 38) => "#,##0",
        (_, 4 | 39 | 40) => "#,##0.00",
        (_, 9) => "0%",
        (_, 10) => "0.00%",
        (_, 14..=17 | 22) => return Form::Date,
        (_, 18..=21 | 45..=47) => return Form::Time,
        _ => return Form::General,
    };
    // Only the letters of the format itself count, not words in quotes, colours or currencies.
    let mut bare = String::new();
    let (mut quoted, mut boxed, mut skip) = (false, false, false);
    for c in code.split(';').next().unwrap_or("").chars() {
        match c {
            _ if skip => skip = false,
            '\\' | '_' | '*' => skip = true,
            '"' => quoted = !quoted,
            '[' if !quoted => boxed = true,
            ']' if boxed => boxed = false,
            _ if quoted || boxed => {}
            _ => bare.push(c.to_ascii_lowercase()),
        }
    }
    if bare.contains("general") || bare.contains('@') {
        Form::General
    } else if bare.contains(['d', 'y']) || bare.contains("mmm") {
        Form::Date
    } else if bare.contains(['h', 's']) {
        Form::Time
    } else if bare.contains(['0', '#']) {
        Form::Fixed(bare.split_once('.').map_or(0, |(_, d)| d.chars().take_while(|c| "0#?".contains(*c)).count()), bare.contains(','), bare.contains('%'))
    } else {
        Form::General
    }
}
/// Day `n` of a sheet as year, month and day.
fn day(n: i64) -> (i32, u32, u32) {
    // Counted from 30 December 1899; before March 1900 Excel is a day off.
    let z = n + (n < 60) as i64 - 25569 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((yoe + era * 400 + (m <= 2) as i64) as i32, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}
fn number(v: f64, f: Form) -> String {
    let time = |v: f64| {
        let m = (v.fract() * 1440.0).round() as u32;
        format!("{}:{:02}", m / 60, m % 60)
    };
    match f {
        Form::Date if (1.0..2958466.0).contains(&v) => {
            let (y, m, d) = day(v as i64);
            let s = crate::cal::date(y, m, d, w!("d MMM yyyy"));
            if v.fract() > 0.0003 { format!("{s} {}", time(v)) } else { s }
        }
        Form::Time | Form::Date if (0.0..1.0).contains(&v) => time(v),
        Form::Fixed(d, apart, share) => {
            let s = format!("{:.d$}", (if share { v * 100.0 } else { v }).abs());
            let (whole, rest) = s.split_at(s.find('.').unwrap_or(s.len()));
            let mut w = String::new();
            for (i, c) in whole.chars().enumerate() {
                if apart && i > 0 && (whole.len() - i) % 3 == 0 {
                    w.push(',');
                }
                w.push(c);
            }
            format!("{}{w}{rest}{}", if v < 0.0 { "-" } else { "" }, if share { "%" } else { "" })
        }
        _ if v != 0.0 && !(1e-6..1e11).contains(&v.abs()) => format!("{v:.5e}"),
        _ => {
            let s = format!("{v:.8}");
            s.trim_end_matches('0').trim_end_matches('.').into()
        }
    }
}

pub fn excel(path: &str) -> Option<Sheet> {
    let z = Zip::open(path)?;
    let book = z.part("xl/workbook.xml")?;
    let all: Vec<&str> = tags(&book).map(|t| t.0).filter(|t| name(t) == "sheet").collect();
    let rels = z.part("xl/_rels/workbook.xml.rels")?;
    let shared = shared(&z.part("xl/sharedStrings.xml").unwrap_or_default());
    let forms = forms(&z.part("xl/styles.xml").unwrap_or_default());
    let read = |sheet: &str| {
        let id = attr(sheet, "r:id")?;
        let to = tags(&rels).map(|t| t.0).find(|t| attr(t, "Id") == Some(id)).and_then(|t| attr(t, "Target"))?;
        let to = to.strip_prefix('/').map_or_else(|| format!("xl/{to}"), String::from);
        Some(Sheet { name: plain(attr(sheet, "name").unwrap_or("")), sheets: all.len(), rows: rows(&z.part(&to)?, &shared, &forms) })
    };
    // The first that has something in it: the first of all may hold only charts.
    let mut blank = None;
    for t in all.iter().filter(|t| !attr(t, "state").is_some_and(|s| s.to_ascii_lowercase().contains("hidden"))).take(20) {
        match read(t) {
            Some(s) if !s.rows.is_empty() => return Some(s),
            s => blank = blank.or(s),
        }
    }
    blank
}
fn shared(x: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut sound = false;
    for (t, text) in tags(x) {
        match name(t) {
            "si" => out.push(String::new()),
            "rPh" => sound = true,
            "t" if !sound => {
                if let Some(s) = out.last_mut() {
                    *s += &plain(text);
                }
            }
            _ if closes(t, "rPh") => sound = false,
            _ => {}
        }
    }
    out
}
fn forms(x: &str) -> Vec<Form> {
    let mut own = HashMap::new();
    let (mut out, mut inside) = (vec![], false);
    for (t, _) in tags(x) {
        match name(t) {
            "numFmt" => {
                if let (Some(i), Some(c)) = (attr(t, "numFmtId").and_then(|i| i.parse().ok()), attr(t, "formatCode")) {
                    own.insert(i, plain(c));
                }
            }
            "cellXfs" => inside = true,
            "xf" if inside => out.push(form(attr(t, "numFmtId").and_then(|i| i.parse().ok()).unwrap_or(0), &own)),
            _ if closes(t, "cellXfs") => inside = false,
            _ => {}
        }
    }
    out
}
fn rows(x: &str, shared: &[String], forms: &[Form]) -> Vec<Vec<Cell>> {
    let mut out: Vec<Vec<Cell>> = vec![];
    let (mut at, mut kind, mut style, mut row, mut next) = (0, "", Form::General, 0, 0);
    for (t, text) in tags(x) {
        match name(t) {
            "row" => {
                row = attr(t, "r").and_then(|r| r.parse().ok()).unwrap_or(row + 1);
                next = 0;
                if row > ROWS {
                    break;
                }
            }
            "c" => {
                at = attr(t, "r").map_or(next, |r| r.bytes().take_while(u8::is_ascii_uppercase).fold(0, |n, b| n * 26 + (b - b'A') as usize + 1).max(1) - 1);
                next = at + 1;
                kind = attr(t, "t").unwrap_or("n");
                style = attr(t, "s").and_then(|s| s.parse::<usize>().ok()).and_then(|s| forms.get(s)).copied().unwrap_or(Form::General);
            }
            "v" | "t" if at < COLS && row > 0 && !t.ends_with('/') => {
                let cell = match (kind, text.parse::<f64>()) {
                    ("s", _) => (text.parse::<usize>().ok().and_then(|i| shared.get(i)).cloned().unwrap_or_default(), false),
                    ("b", _) => (if text == "1" { "TRUE" } else { "FALSE" }.into(), false),
                    ("n", Ok(v)) => (number(v, style), true),
                    _ => (plain(text), false),
                };
                if out.len() < row {
                    out.resize(row, vec![]);
                }
                let r = &mut out[row - 1];
                if r.len() <= at {
                    r.resize(at + 1, Default::default());
                }
                r[at].0 += &cell.0.replace(['\r', '\n'], " ");
                r[at].1 = cell.1;
            }
            _ => {}
        }
    }
    out
}

/// The words of the older formats, through the reader Windows uses for its own search.
pub fn old(path: &str) -> Option<Vec<Para>> {
    let path = HSTRING::from(path);
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let s = filter(&path);
        CoUninitialize();
        s
    })
    .join()
    .ok()?
    .map(|s| s.replace(['\u{7}', '\u{b}'], "   ").lines().map(|l| (l.trim_end().chars().filter(|c| !c.is_control()).collect(), false)).take(400).collect::<Vec<Para>>())
    .filter(|l| l.iter().any(|l| !l.0.is_empty()))
}
unsafe fn filter(path: &HSTRING) -> Option<String> {
    let mut p = std::ptr::null_mut();
    LoadIFilter(path, None, &mut p).ok()?;
    let f = IFilter::from_raw(p);
    let mut flags = 0;
    if f.Init(0, &[], &mut flags) != 0 {
        return None;
    }
    let mut out = String::new();
    let mut c = STAT_CHUNK::default();
    while out.len() < 100_000 && f.GetChunk(&mut c) == 0 {
        if c.flags.0 & CHUNK_TEXT.0 == 0 {
            continue;
        }
        if c.breakType.0 >= CHUNK_EOS.0 && !out.is_empty() {
            out.push('\n');
        }
        let mut b = [0u16; 4096];
        loop {
            let mut n = b.len() as u32 - 1;
            if f.GetText(&mut n, PWSTR(b.as_mut_ptr())) < 0 || n == 0 || out.len() > 100_000 {
                break;
            }
            out += &sys::from_wide(&b[..(n as usize).min(b.len())]);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        let own = HashMap::from([(164, "0.0%".to_string()), (165, "\"day\" 0".into()), (166, "[$₹-4009] #,##0.00".into()), (167, "dd/mm/yyyy".into()), (168, "[Red]General".into())]);
        assert_eq!([164, 165, 166, 167, 168, 0, 14, 20].map(|i| form(i, &own)), [Form::Fixed(1, false, true), Form::Fixed(0, false, false), Form::Fixed(2, true, false), Form::Date, Form::General, Form::General, Form::Date, Form::Time]);
        assert_eq!((day(46023), day(1), day(61), day(45351)), ((2026, 1, 1), (1900, 1, 1), (1900, 3, 1), (2024, 2, 29)));
        assert_eq!(number(0.285, Form::Fixed(1, false, true)), "28.5%");
        assert_eq!(number(-1234567.891, Form::Fixed(2, true, false)), "-1,234,567.89");
        assert_eq!([0.1 + 0.2, 42.0, 0.0, -2.5].map(|v| number(v, Form::General)), ["0.3", "42", "0", "-2.5"]);
        assert_eq!(number(0.5, Form::Time), "12:00");
    }
    #[test]
    fn sheets() {
        let s = shared("<sst><si><t>Name</t></si><si><r><t>A &amp; </t></r><r><t>B</t></r><rPh><t>x</t></rPh></si></sst>");
        assert_eq!(s, ["Name", "A & B"]);
        let r = rows("<sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"C1\" t=\"s\"><v>1</v></c></row><row r=\"3\"><c r=\"B3\"><f>A1</f><v>1.5</v></c><c r=\"C3\" t=\"inlineStr\"><is><t>hi</t></is></c></row></sheetData>", &s, &[]);
        assert_eq!(r.len(), 3);
        assert_eq!((r[0][0].0.as_str(), r[0][1].0.as_str(), r[0][2].0.as_str(), r[1].len()), ("Name", "", "A & B", 0));
        assert_eq!((r[2][1].clone(), r[2][2].clone()), (("1.5".into(), true), ("hi".into(), false)));
    }
    /// Reads every document under OFFICE_DIRS (split by ;) and says only how it went.
    #[test]
    #[ignore]
    fn real_files() {
        use std::os::windows::fs::MetadataExt;
        let mut dirs: Vec<std::path::PathBuf> = std::env::var("OFFICE_DIRS").unwrap().split(';').map(Into::into).collect();
        let mut seen: HashMap<String, (u32, u32, u128)> = HashMap::new();
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let (p, Ok(m)) = (e.path(), e.metadata()) else { continue };
                let hidden = e.file_name().to_string_lossy().starts_with(['.', '~']) || e.file_name() == "node_modules";
                if hidden || m.file_attributes() & (0x400000 | 0x1000 | 0x400) != 0 {
                    continue;
                }
                if m.is_dir() {
                    dirs.push(p);
                    continue;
                }
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let path = p.to_string_lossy().into_owned();
                let t = std::time::Instant::now();
                let ok = match ext.as_str() {
                    "docx" => word(&path).is_some_and(|w| w.iter().any(|w| !w.0.is_empty())),
                    "doc" => old(&path).is_some(),
                    "xlsx" => excel(&path).is_some_and(|s| !s.rows.is_empty()),
                    "xls" => old(&path).is_some(),
                    _ => continue,
                };
                let s = seen.entry(ext.clone()).or_default();
                (s.0, s.1, s.2) = (s.0 + ok as u32, s.1 + !ok as u32, s.2.max(t.elapsed().as_millis()));
                if !ok {
                    println!("not read: a {ext} of {} KB, starts {:02x?}", m.len() / 1024, std::fs::read(&p).map(|b| b[..b.len().min(4)].to_vec()));
                }
            }
        }
        println!("kind: read, not read, slowest ms: {seen:?}");
    }
    #[test]
    fn documents() {
        let x = "<w:body><w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Top</w:t></w:r></w:p><w:p><w:r><w:t xml:space=\"preserve\">a &lt;b&gt; </w:t></w:r><w:r><w:t>c</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>y</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p/></w:body>";
        assert_eq!(words(x).unwrap(), [("Top".into(), true), ("a <b> c".into(), false), ("x    |   y".into(), false)]);
    }
}
