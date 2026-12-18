use image::{DynamicImage, GrayImage};

pub type BoxPx = [u32; 4];

// Project local contrasts along candidate slopes. A printed rule survives
// blur and uneven paper brightness better than a global black threshold.
fn locate(gray: &GrayImage) -> Option<(BoxPx, f32, f32, f32)> {
    let (w, h) = gray.dimensions();
    let k = ((w as f32 * 0.004).round() as u32).max(1);
    if h <= 2 * k {
        return None;
    }
    let mut points = vec![];
    for y in k..h - k {
        for x in 0..w {
            let v = |y| gray.get_pixel(x, y)[0];
            if v(y - k).min(v(y + k)).saturating_sub(v(y)) > 24 {
                points.push((x as f32, y as f32))
            }
        }
    }
    let mut best = 0;
    let mut lines = vec![];
    let mut slope = 0.;
    for step in -70..=70 {
        let s = step as f32 / 1000.;
        let mut counts = vec![0u32; (h + w) as usize];
        for &(x, y) in &points {
            counts[(y + s * (x - w as f32 / 2.) + w as f32 / 2.).round() as usize] += 1
        }
        let cutoff = (w as f32 * 0.40) as u32;
        let mut peaks: Vec<usize> = vec![];
        for (i, &n) in counts.iter().enumerate().filter(|(_, n)| **n > cutoff) {
            if let Some(last) = peaks.last_mut().filter(|p| i - **p <= k as usize) {
                if n > counts[*last] {
                    *last = i
                }
            } else {
                peaks.push(i)
            }
        }
        let score = peaks.iter().map(|&i| counts[i] as u64).sum::<u64>();
        if peaks.len() >= 3 && score > best {
            best = score;
            lines = peaks;
            slope = s
        }
    }
    let top = *lines.first()? as f32 - w as f32 / 2.;
    let bottom = *lines.last()? as f32 - w as f32 / 2.;
    let margin = slope.abs() * w as f32 / 2. + 12.;
    let y = (top - margin).max(0.) as u32;
    Some((
        [0, y, w, ((bottom + margin).ceil() as u32).min(h) - y],
        slope,
        top,
        bottom,
    ))
}

pub fn crop(page: &DynamicImage) -> Option<(BoxPx, DynamicImage)> {
    let (bbox, slope, top, bottom) = locate(&page.to_luma8())?;
    let (sin, cos) = slope.atan().sin_cos();
    let (cx, cy) = (page.width() as f32 / 2., page.height() as f32 / 2.);
    let first = (top - cy) * cos - 12.;
    let height = ((bottom - top) * cos + 24.).round() as u32;
    let aligned = image::RgbaImage::from_fn(page.width(), height, |x, y| {
        let dx = x as f32 - cx;
        let dy = y as f32 + first;
        image::imageops::interpolate_bilinear(
            page,
            cx + dx * cos + dy * sin,
            cy - dx * sin + dy * cos,
        )
        .unwrap_or(image::Rgba([255; 4]))
    });
    Some((bbox, aligned.into()))
}
#[cfg(any(test, debug_assertions))]
pub fn detect(gray: &GrayImage) -> Option<BoxPx> {
    locate(gray).map(|r| r.0)
}
#[test]
fn invoice_grid() {
    for name in ["invoice", "form", "letter"] {
        for variant in ["", "_rough", "_awful"] {
            let im = image::open(format!("../samples/{name}{variant}.png")).unwrap();
            let region = detect(&im.to_luma8());
            println!("{name}{variant}: {region:?}");
            assert_eq!(region.is_some(), name == "invoice");
        }
    }
}
