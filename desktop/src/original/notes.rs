use super::*;

struct Paper {
    width: usize,
    ink: Vec<bool>,
}

impl Paper {
    fn load(path: &Path) -> Result<Self> {
        let image = image::open(path)?.into_rgba8();
        // Use grid's paper contrast on every channel, including coloured logos.
        let ink = image
            .pixels()
            .map(|p| {
                let [r, g, b, a] = p.0;
                u16::from(255 - r.min(g).min(b)) * u16::from(a) > 24 * 255
            })
            .collect();
        Ok(Self {
            width: image.width() as usize,
            ink,
        })
    }

    fn reserve(&mut self, [x, y, w, h]: [f32; 4]) {
        let left = (x as usize).min(self.width);
        let right = ((x + w).ceil() as usize).min(self.width);
        let bottom = ((y + h).ceil() as usize).min(self.ink.len() / self.width);
        for row in y as usize..bottom {
            self.ink[row * self.width + left..row * self.width + right].fill(true);
        }
    }

    fn nearest(&self, at: BoxPx, width: f32, height: f32) -> Option<[f32; 4]> {
        let [x, y, w, h] = at.map(|v| v as f32);
        let (cw, ch) = (width.ceil() as usize, height.ceil() as usize);
        let (target_x, target_y) = (x + (w - width) / 2., y + (h - height) / 2.);
        let mut best = None;
        let mut distance = f32::INFINITY;
        // A run of cw columns, each blank for the last ch rows, fits the whole label.
        let mut blank = vec![0; self.width];
        for (row, pixels) in self.ink.chunks_exact(self.width).enumerate() {
            let mut run = 0;
            for (col, &ink) in pixels.iter().enumerate() {
                blank[col] = if ink { 0 } else { blank[col] + 1 };
                run = if blank[col] >= ch { run + 1 } else { 0 };
                if run >= cw {
                    let left = (col + 1 - cw) as f32;
                    let top = (row + 1 - ch) as f32;
                    let d = (left - target_x).powi(2) + (top - target_y).powi(2);
                    if d < distance {
                        distance = d;
                        best = Some([left, top, width, height]);
                    }
                }
            }
        }
        best
    }
}

impl Page {
    pub(super) fn write_labels(
        &mut self,
        pdf: &mut Document,
        font: &mut Font,
        path: &Path,
        printed: usize,
    ) -> Result<()> {
        if self.labels.is_empty() {
            return Ok(());
        }
        let mut paper = Paper::load(path)?;
        // The PNG already contains the original print. Add only the new markup.
        for &rect in &self.occupied[printed..] {
            paper.reserve(rect);
        }
        for (at, text, mark) in std::mem::take(&mut self.labels) {
            let (w, h) = self.label_size(font, at[3] as f32, &text);
            if let Some(rect) = paper.nearest(at, w, h) {
                self.annotate(pdf, font, rect, &text, mark)?;
                paper.reserve(rect);
                self.occupied.push(rect);
            } else {
                self.margin_notes.push((text, mark));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_share_space_without_crossing_a_rule_or_each_other() {
        let mut paper = Paper {
            width: 6,
            ink: vec![false; 6 * 4],
        };
        let at = [0, 0, 6, 1];
        paper.reserve(at.map(|v| v as f32));
        paper.reserve([2., 1., 1., 3.]);
        let next = |p: &Paper| p.nearest(at, 2., 3.);
        let first = next(&paper).unwrap();
        assert_eq!(first, [3., 1., 2., 3.]);
        paper.reserve(first);
        let second = next(&paper).unwrap();
        assert_eq!(second, [0., 1., 2., 3.]);
        paper.reserve(second);
        assert!(next(&paper).is_none());
    }
}
