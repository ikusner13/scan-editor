use anyhow::{Result, ensure};
use image::{DynamicImage, RgbImage};
use ort::{session::Session, value::Tensor};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
pub type BoxPx = [u32; 4];
type Point = [f32; 2];
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Region {
    pub kind: String,
    pub quad: [Point; 4],
    pub page: usize,
    pub score: f32,
    query: usize,
}
fn lerp(a: Point, b: Point, t: f32) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
fn cross(a: Point, b: Point, p: Point) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
fn area(p: &[Point]) -> f32 {
    p.windows(2)
        .map(|ab| cross(p[0], ab[0], ab[1]))
        .sum::<f32>()
        .abs()
        / 2.
}
fn intersection(a: &Region, b: &Region) -> f32 {
    let mut poly = a.quad.to_vec();
    for i in 0..4 {
        let side = |p| cross(b.quad[i], b.quad[(i + 1) % 4], p);
        let mut next = vec![];
        for j in 0..poly.len() {
            let (p, q) = (poly[j], poly[(j + 1) % poly.len()]);
            let (x, y) = (side(p), side(q));
            if x >= 0. {
                next.push(p)
            }
            if (x >= 0.) != (y >= 0.) {
                next.push(lerp(p, q, x / (x - y)))
            }
        }
        poly = next;
    }
    area(&poly)
}
impl Region {
    pub fn rectangular(kind: &str, page: usize, [x, y, w, h]: BoxPx) -> Self {
        Self {
            kind: kind.into(),
            page,
            score: 1.,
            query: 0,
            quad: [
                [x as f32, y as f32],
                [(x + w) as f32, y as f32],
                [(x + w) as f32, (y + h) as f32],
                [x as f32, (y + h) as f32],
            ],
        }
    }
    pub fn bbox(&self) -> BoxPx {
        let min = |i: usize| self.quad.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min) as u32;
        let max = |i: usize| self.quad.iter().map(|p| p[i]).fold(0., f32::max).ceil() as u32;
        [min(0), min(1), max(0) - min(0), max(1) - min(1)]
    }
    pub fn figure(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "image" | "chart" | "header_image" | "footer_image"
        )
    }
    pub fn crop(&self, page: &DynamicImage) -> DynamicImage {
        let [a, b, c, d] = self.quad;
        let len = |p: Point, q: Point| (p[0] - q[0]).hypot(p[1] - q[1]);
        let w = len(a, b).max(len(d, c)).round().max(1.) as u32;
        let h = len(a, d).max(len(b, c)).round().max(1.) as u32;
        image::RgbaImage::from_fn(w, h, |x, y| {
            let t = x as f32 / w as f32;
            let [u, v] = lerp(lerp(a, b, t), lerp(d, c, t), y as f32 / h as f32);
            image::imageops::interpolate_bilinear(page, u, v).unwrap_or(image::Rgba([255; 4]))
        })
        .into()
    }
}
const SIZE: usize = 800;
// OpenCV INTER_CUBIC uses Keys' cubic kernel with a = -0.75 and half-pixel centers.
fn weights(index: usize, dim: u32) -> [(usize, f32); 4] {
    let x = (index as f32 + 0.5) * dim as f32 / SIZE as f32 - 0.5;
    std::array::from_fn(|k| {
        let p = x.floor() as i32 + k as i32 - 1;
        let t = (x - p as f32).abs();
        let w = if t <= 1. {
            (1.25 * t - 2.25) * t * t + 1.
        } else {
            ((-0.75 * t + 3.75) * t - 6.) * t + 3.
        };
        (p.clamp(0, dim as i32 - 1) as usize, w)
    })
}
fn input(im: RgbImage) -> Vec<f32> {
    let (w, h) = im.dimensions();
    let stride = w as usize * 3;
    let mut out = vec![0.; SIZE * SIZE * 3];
    let xs: Vec<_> = (0..SIZE).map(|x| weights(x, w)).collect();
    let data = im.as_raw();
    for y in 0..SIZE {
        let ys = weights(y, h);
        for (x, xx) in xs.iter().enumerate() {
            let mut rgb = [0.; 3];
            for (j, b) in ys {
                for &(i, a) in xx {
                    let k = stride * j + 3 * i;
                    for ch in 0..3 {
                        rgb[ch] += data[k + ch] as f32 * a * b
                    }
                }
            }
            for ch in 0..3 {
                out[ch * SIZE * SIZE + y * SIZE + x] = rgb[ch].round().clamp(0., 255.) / 255.;
            }
        }
    }
    out
}
pub struct Layout {
    session: Session,
    labels: Vec<String>,
}
impl Layout {
    pub fn load(dir: &Path) -> Result<Self> {
        let labels = fs::read_to_string(dir.join("inference.yml"))?
            .lines()
            .skip_while(|s| *s != "label_list:")
            .skip(1)
            .map_while(|s| s.strip_prefix("- ").map(String::from))
            .collect();
        let env = ort::init()
            .with_telemetry(false)
            .with_execution_providers([ort::ep::CPU::default().build()])
            .build()?;
        let session = Session::builder(&env)?.commit_from_file(dir.join("inference.onnx"))?;
        Ok(Self { session, labels })
    }
    pub fn detect(&mut self, im: &DynamicImage, page: usize) -> Result<Vec<Region>> {
        let (w, h) = (im.width() as f32, im.height() as f32);
        let s = SIZE as f32;
        let outputs = self.session.run(ort::inputs![
 "im_shape"=>Tensor::from_array(([1,2],vec![s,s]))?,
 "image"=>Tensor::from_array(([1,3,SIZE,SIZE],input(im.to_rgb8())))?,
 "scale_factor"=>Tensor::from_array(([1,2],vec![s/h,s/w]))?])?;
        let (_, boxes) = outputs[0].try_extract_tensor::<f32>()?;
        let (_, qi) = outputs[2].try_extract_tensor::<i64>()?;
        let (shape, rel) = outputs[3].try_extract_tensor::<f32>()?;
        let (_, next) = outputs[4].try_extract_tensor::<f32>()?;
        let mut candidates = vec![];
        for (b, &id) in boxes.as_chunks::<10>().0.iter().zip(qi) {
            if b[1] <= 0.3 || b[0] < 0. {
                continue;
            }
            let quad =
                std::array::from_fn(|i| [b[2 + i * 2].clamp(0., w), b[3 + i * 2].clamp(0., h)]);
            let region = Region {
                kind: self.labels[b[0] as usize].clone(),
                quad,
                page,
                score: b[1],
                query: id as usize,
            };
            let [_, _, bw, bh] = region.bbox();
            if bw >= 6 && bh >= 6 && area(&quad) > 0. {
                candidates.push(region)
            }
        }
        let mut ids: Vec<_> = candidates.iter().map(|r| r.query).collect();
        ids.sort_unstable();
        ids.dedup();
        let order = crate::order::decode(&ids, rel, next, shape[1] as usize);
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Region> = vec![];
        for r in candidates {
            if kept.iter().any(|k| {
                let both = intersection(k, &r);
                both / (area(&k.quad) + area(&r.quad) - both)
                    >= if k.kind == r.kind { 0.6 } else { 0.98 }
            }) {
                continue;
            }
            kept.push(r)
        }
        let full = if w > h { 0.82 } else { 0.93 };
        if kept
            .iter()
            .any(|r| r.kind != "image" || area(&r.quad) <= full * w * h)
        {
            kept.retain(|r| r.kind != "image" || area(&r.quad) <= full * w * h)
        }
        // A line spanning two separately detected columns is often a duplicate
        // of the last line on each side. Prefer the two disjoint fragments.
        let split = |r: &Region| {
            if r.kind != "text" {
                return false;
            }
            let parts: Vec<_> = kept
                .iter()
                .filter(|k| {
                    k.kind == "text"
                        && area(&k.quad) < area(&r.quad) * 0.8
                        && intersection(k, r) > area(&k.quad) * 0.55
                })
                .collect();
            parts.iter().any(|a| {
                parts
                    .iter()
                    .any(|b| a.bbox()[0] + a.bbox()[2] < b.bbox()[0])
            })
        };
        let kept: Vec<_> = kept.iter().filter(|r| !split(r)).cloned().collect();
        let mut regions: Vec<_> = kept
            .iter()
            .filter(|r| {
                if r.kind == "seal" {
                    return false;
                }
                let threshold = if r.kind == "inline_formula" { 0.5 } else { 0.7 };
                !kept.iter().any(|k| {
                    k.kind != "seal"
                        && area(&k.quad) > area(&r.quad)
                        && intersection(k, r) > threshold * area(&r.quad)
                })
            })
            .cloned()
            .collect();
        regions.sort_by_key(|r| order.iter().position(|&i| i == r.query));
        // A short line below both columns (e.g. a signature) closes the section.
        if let Some(bottom) = regions.iter().max_by_key(|r| r.bbox()[1]) {
            let [x, y, _, bh] = bottom.bbox();
            if bottom.kind == "text"
                && x < w as u32 / 4
                && bh < h as u32 / 16
                && regions.iter().any(|r| r.bbox()[0] > w as u32 / 2)
                && regions
                    .iter()
                    .all(|r| r.query == bottom.query || r.bbox()[1] + r.bbox()[3] <= y)
            {
                let id = bottom.query;
                regions.sort_by_key(|r| r.query == id);
            }
        }
        ensure!(
            !regions.is_empty(),
            "No readable regions on page {}",
            page + 1
        );
        Ok(regions)
    }
}

// A full-page reading keeps field names and values in context. Keep complex
// layouts and multi-page documents on the region path.
pub fn simple(regions: &[Region], w: u32) -> bool {
    !regions
        .iter()
        .any(|r| r.figure() || r.kind.contains("formula") || r.kind == "footnote")
        && !regions.iter().any(|a| {
            regions.iter().any(|b| {
                let [x, y, bw, bh] = a.bbox();
                let [u, v, _, vh] = b.bbox();
                x + bw < u && y < v + vh && v < y + bh && bw > w / 6
            })
        })
}
