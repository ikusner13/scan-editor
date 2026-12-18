use crate::{doc::Unit, layout::BoxPx};
use regex::Regex;

type Rows = Vec<Vec<String>>;
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn table(s: &str) -> Rows {
    if s.contains("<fcel>") || s.contains("<ecel>") {
        let cell = Regex::new(r"(?s)<([fexul])cel>([^<]*)").unwrap();
        return s
            .split("<nl>")
            .map(|row| {
                cell.captures_iter(row)
                    .map(|c| {
                        if &c[1] == "f" {
                            norm(&c[2])
                        } else {
                            String::new()
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|r| !r.is_empty())
            .collect();
    }
    let row = Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").unwrap();
    let cell = Regex::new(r"(?is)<t[dh]\b[^>]*>(.*?)</t[dh]>").unwrap();
    let tags = Regex::new("<[^>]+>").unwrap();
    row.captures_iter(s)
        .map(|r| {
            cell.captures_iter(&r[1])
                .map(|c| {
                    norm(&html_escape::decode_html_entities(
                        &tags.replace_all(&c[1], ""),
                    ))
                })
                .collect::<Vec<_>>()
        })
        .filter(|r| !r.is_empty())
        .collect()
}

fn cleanup(s: &str) -> String {
    let latex =
        Regex::new(r"\\(?:underline|text|textbf|mathrm|mathbf|mathit|operatorname)\s*\{([^{}]*)\}")
            .unwrap();
    let mut s = s
        .replace("**", "")
        .replace(r"\(", "")
        .replace(r"\)", "")
        .replace(r"\[", "")
        .replace(r"\]", "");
    while latex.is_match(&s) {
        s = latex.replace_all(&s, "$1").into_owned()
    }
    let frac = Regex::new(r"\\(?:d|t)?frac\s*\{([^{}]+)\}\s*\{([^{}]+)\}").unwrap();
    while frac.is_match(&s) {
        s = frac.replace_all(&s, "$1/$2").into_owned()
    }
    for (op, sign) in [
        (r"\pm", "±"),
        (r"\times", "×"),
        (r"\cdot", "·"),
        (r"\leq", "≤"),
        (r"\geq", "≥"),
        (r"\varnothing", "Ø"),
        (r"\emptyset", "Ø"),
        (r"\O", "Ø"),
        (r"\phi", "φ"),
        (r"\Phi", "Φ"),
        (r"\circ", "°"),
        (r"\left", ""),
        (r"\right", ""),
        (r"\,", " "),
        (r"\;", " "),
        (r"\ ", " "),
    ] {
        s = s.replace(op, sign);
    }
    s = s
        .replace(r"\$", "$")
        .replace("^{°}", "°")
        .replace("^°", "°")
        .replace("{}°", "°");
    let power = Regex::new(r"\^\s*\{([0-9 /+-]+)\}").unwrap();
    s = power
        .replace_all(&s, |c: &regex::Captures| {
            c[1].chars()
                .filter_map(|ch| {
                    "0123456789/+-"
                        .find(ch)
                        .and_then(|i| "⁰¹²³⁴⁵⁶⁷⁸⁹⁄⁺⁻".chars().nth(i))
                })
                .collect::<String>()
        })
        .into_owned();
    s = Regex::new(r"\$([^$\n]+)\$")
        .unwrap()
        .replace_all(&s, "$1")
        .into_owned();
    Regex::new(r"<\|LOC_\d+\|>")
        .unwrap()
        .replace_all(&s, "")
        .into_owned()
}
fn lines(raw: &str) -> Rows {
    let tables = Regex::new("(?is)<table[^>]*>.*?</table>").unwrap();
    let aligned = Regex::new(r"\t| {3,}").unwrap();
    let mut result = vec![];
    let mut pos = 0;
    let plain = |text: &str, out: &mut Rows| {
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if line.starts_with('|') {
                let row: Vec<_> = line.trim_matches('|').split('|').map(norm).collect();
                if row.iter().any(|c| !c.trim_matches(['-', ':']).is_empty()) {
                    out.push(row)
                }
            } else if line.contains("<fcel>") {
                out.extend(table(line))
            } else {
                let cells = aligned.split(line).map(norm).collect::<Vec<_>>();
                out.push(if cells.len() >= 3 {
                    cells
                } else {
                    vec![norm(line)]
                });
            }
        }
    };
    for m in tables.find_iter(raw) {
        plain(&raw[pos..m.start()], &mut result);
        result.extend(table(m.as_str()));
        pos = m.end()
    }
    plain(&raw[pos..], &mut result);
    result
}

pub fn context(raw: &str, crop: Option<&str>, bbox: Option<BoxPx>, page: usize) -> Vec<Unit> {
    let mut rows = lines(&cleanup(raw));
    let grid = crop.map(|s| table(&cleanup(s))).unwrap_or_default();
    let mut start = None;
    if !grid.is_empty() {
        let tokens = |line: &[String]| {
            line.join(" ")
                .split_whitespace()
                .map(|s| {
                    s.trim_matches(|c: char| !c.is_alphanumeric())
                        .to_lowercase()
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        };
        let keys: Vec<_> = grid.iter().map(|r| tokens(r)).collect();
        let mut kept = vec![];
        for row in rows {
            let words = tokens(&row);
            let matches = keys.iter().any(|key| {
                let shared = words.iter().filter(|w| key.contains(w)).count();
                shared >= 2 && shared * 2 >= words.len() && shared * 2 >= key.len()
            });
            if matches {
                start.get_or_insert(kept.len());
            } else {
                kept.push(row)
            }
        }
        let i = *start.get_or_insert(kept.len());
        kept.splice(i..i, grid.clone());
        rows = kept;
    }
    let mut out = vec![];
    let mut r = 0;
    for (i, row) in rows.into_iter().enumerate() {
        let inside = start.is_some_and(|j| i >= j && i < j + grid.len());
        let is_table = inside || row.len() > 1;
        for (c, value) in row.into_iter().enumerate() {
            let title = !is_table && (value.starts_with('#') || i == 0);
            let text = value.trim_start_matches('#').trim().to_owned();
            out.push(Unit {
                kind: if inside { "table" } else { "page" }.into(),
                original: text.clone(),
                text,
                page,
                title,
                cell: is_table.then_some((r, c)),
                bbox: if inside { bbox } else { None },
                ..Default::default()
            });
        }
        r = if is_table { r + 1 } else { 0 };
    }
    out
}
pub fn region(raw: &str, kind: &str, page: usize, bbox: BoxPx) -> Vec<Unit> {
    let mut text = cleanup(raw);
    if kind.contains("formula") {
        // Formula recognition may tokenize a decimal into individual digits.
        text = Regex::new(r"\d+\.\s*\d(?:\s+\d)+")
            .unwrap()
            .replace_all(&text, |m: &regex::Captures| m[0].replace(' ', ""))
            .into_owned();
    }
    let rows = if kind == "table" {
        table(&text)
    } else {
        vec![]
    };
    let make = |text: String, cell| Unit {
        original: text.clone(),
        text,
        page,
        cell,
        bbox: Some(bbox),
        kind: kind.to_owned(),
        title: matches!(kind, "paragraph_title" | "doc_title"),
        ..Default::default()
    };
    if rows.is_empty() {
        return vec![make(norm(text.trim().trim_start_matches('#')), None)];
    }
    let mut result = vec![];
    for (r, row) in rows.into_iter().enumerate() {
        for (c, value) in row.into_iter().enumerate() {
            result.push(make(value, Some((r, c))))
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn otsl() {
        assert_eq!(
            table("<fcel> A<ecel><lcel><nl><fcel>5<ucel><xcel><nl>"),
            [["A", "", ""], ["5", "", ""]]
        );
    }
    #[test]
    fn html() {
        assert_eq!(
            table("<table><tr><th>A &amp; B</th><td colspan='2'><b>3</b></td></tr></table>"),
            [["A & B", "3"]]
        );
    }
    #[test]
    fn technical_markup() {
        assert_eq!(
            cleanup(r"5 $\pm$ 0.5, 40^{\circ}F, ^{1} \underline{\text{PVC}} R^{2/3}"),
            "5 ± 0.5, 40°F, ¹ PVC R²⁄³"
        );
    }
}
