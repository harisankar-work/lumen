//! Sums and conversions typed into the search field.

/// The answer to `text`, if it is a sum or a conversion.
pub fn answer(text: &str) -> Option<String> {
    let t = text.trim().to_lowercase().replace(['×', '·'], "*").replace('÷', "/").replace(',', "");
    if let Some(a) = convert(&t) {
        return Some(a);
    }
    // A lone number is not a question.
    if !t.contains(|c: char| "+-*/^%(".contains(c)) || !t.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    if let Some((p, of)) = t.split_once("% of ") {
        return Some(show(eval(p)? / 100.0 * eval(of)?));
    }
    Some(show(eval(&t)?))
}

pub fn show(v: f64) -> String {
    if !v.is_finite() {
        return "Not a number".into();
    }
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-6) {
        return format!("{v:e}");
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let (sign, s) = s.strip_prefix('-').map_or(("", s), |s| ("-", s));
    let (int, frac) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}{}", frac.map(|f| format!(".{f}")).unwrap_or_default())
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    deep: u32,
}
pub fn eval(t: &str) -> Option<f64> {
    let mut p = P { s: t.as_bytes(), i: 0, deep: 0 };
    let v = p.sum()?;
    p.gap();
    (p.i == p.s.len()).then_some(v)
}
impl P<'_> {
    fn gap(&mut self) {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.gap();
        let y = self.s.get(self.i) == Some(&c);
        self.i += y as usize;
        y
    }
    fn sum(&mut self) -> Option<f64> {
        self.deep += 1;
        if self.deep > 60 {
            return None;
        }
        let mut v = self.product()?;
        loop {
            if self.eat(b'+') {
                v += self.product()?;
            } else if self.eat(b'-') {
                v -= self.product()?;
            } else {
                self.deep -= 1;
                return Some(v);
            }
        }
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.sign()?;
        loop {
            if self.eat(b'*') {
                v *= self.sign()?;
            } else if self.eat(b'/') {
                v /= self.sign()?;
            } else {
                return Some(v);
            }
        }
    }
    fn sign(&mut self) -> Option<f64> {
        let mut minus = false;
        while self.eat(b'-') {
            minus = !minus;
        }
        let v = self.power()?;
        Some(if minus { -v } else { v })
    }
    fn power(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while self.eat(b'%') {
            v /= 100.0;
        }
        if self.eat(b'^') {
            self.deep += 1;
            if self.deep > 60 {
                return None;
            }
            v = v.powf(self.sign()?);
            self.deep -= 1;
        }
        Some(v)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.eat(b'(') {
            let v = self.sum()?;
            return self.eat(b')').then_some(v);
        }
        self.gap();
        let from = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            self.i += 1;
        }
        if self.i > from {
            return std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok();
        }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        let name = std::str::from_utf8(&self.s[from..self.i]).ok()?;
        if name == "pi" {
            return Some(std::f64::consts::PI);
        }
        if !self.eat(b'(') {
            return None;
        }
        let v = self.sum()?;
        if !self.eat(b')') {
            return None;
        }
        Some(match name {
            "sqrt" => v.sqrt(),
            "abs" => v.abs(),
            "round" => v.round(),
            "ln" => v.ln(),
            "log" => v.log10(),
            "sin" => v.to_radians().sin(),
            "cos" => v.to_radians().cos(),
            "tan" => v.to_radians().tan(),
            _ => return None,
        })
    }
}

/// Kind of quantity, size in its base unit, names.
const UNITS: &[(u8, f64, &[&str])] = &[
    (0, 1.0, &["m", "metre", "metres", "meter", "meters"]),
    (0, 1000.0, &["km", "kilometres", "kilometers"]),
    (0, 0.01, &["cm"]),
    (0, 0.001, &["mm"]),
    (0, 1609.344, &["mi", "mile", "miles"]),
    (0, 0.3048, &["ft", "foot", "feet"]),
    (0, 0.0254, &["in", "inch", "inches"]),
    (0, 0.9144, &["yd", "yard", "yards"]),
    (1, 1.0, &["g", "gram", "grams"]),
    (1, 1000.0, &["kg", "kilos"]),
    (1, 453.59237, &["lb", "lbs", "pound", "pounds"]),
    (1, 28.349523125, &["oz", "ounce", "ounces"]),
    (2, 1.0, &["b", "bytes"]),
    (2, 1024.0, &["kb"]),
    (2, 1048576.0, &["mb"]),
    (2, 1073741824.0, &["gb"]),
    (2, 1099511627776.0, &["tb"]),
    (3, 1.0, &["l", "litre", "litres", "liter", "liters"]),
    (3, 0.001, &["ml"]),
    (3, 3.785411784, &["gal", "gallon", "gallons"]),
    (4, 1.0, &["s", "sec", "seconds"]),
    (4, 60.0, &["min", "minutes"]),
    (4, 3600.0, &["h", "hours", "hour"]),
    (4, 86400.0, &["day", "days"]),
];
fn convert(t: &str) -> Option<String> {
    let (a, to) = t.split_once(" in ").or_else(|| t.split_once(" to "))?;
    let at = a.find(|c: char| c.is_ascii_alphabetic())?;
    let (v, from, to) = (eval(a[..at].trim())?, a[at..].trim(), to.trim());
    let heat = |s: &str| matches!(s, "c" | "celsius" | "f" | "fahrenheit");
    if heat(from) && heat(to) {
        let c = if from.starts_with('f') { (v - 32.0) / 1.8 } else { v };
        return Some(if to.starts_with('f') { format!("{} °F", show(c * 1.8 + 32.0)) } else { format!("{} °C", show(c)) });
    }
    let unit = |s: &str| UNITS.iter().find(|u| u.2.contains(&s));
    let (f, g) = (unit(from)?, unit(to)?);
    (f.0 == g.0).then(|| format!("{} {to}", show(v * f.1 / g.1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums() {
        for (q, a) in [("2+3*4", "14"), ("18% of 2400", "432"), ("(1+2)^2", "9"), ("-3--4", "1"), ("1,200*3", "3,600"), ("sqrt(16)+1", "5"), ("10/4", "2.5"), ("2^3^2", "512"), ("50%*8", "4"), ("-1234567-1", "-1,234,568")] {
            assert_eq!(answer(q).as_deref(), Some(a), "{q}");
        }
    }
    #[test]
    fn conversions() {
        assert_eq!(answer("5 km in miles").as_deref(), Some("3.106856 miles"));
        assert_eq!(answer("100 f to c").as_deref(), Some("37.777778 °C"));
        assert_eq!(answer("2 gb in mb").as_deref(), Some("2,048 mb"));
    }
    #[test]
    fn not_sums() {
        for q in ["chrome", "42", "7-zip", "c++", "wi-fi", "5 km in kg", "(", "1+", "", "file (1)"] {
            assert_eq!(answer(q), None, "{q}");
        }
        assert_eq!(answer(&"(".repeat(5000)), None);
        assert_eq!(answer(&("1".to_string() + &"^1".repeat(5000))), None);
    }
}
