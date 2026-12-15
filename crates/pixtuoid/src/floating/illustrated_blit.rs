//! Final illustrated frame transfer to a softbuffer XRGB surface.
use image::RgbImage;

const MATTE: u32 = 0x16232b;

#[derive(Default)]
pub(crate) struct SurfaceBlit {
    key: (u32, u32, u32, u32),
    nearest_x: Vec<usize>,
    nearest_y: Vec<usize>,
    triangle_x: Axis,
    triangle_y: Axis,
    filtered_row: Vec<f32>,
}

#[derive(Default)]
struct Axis {
    // (input start, weights start); the sentinel gives the final tap count.
    spans: Vec<(usize, usize)>,
    weights: Vec<f32>,
}

impl Axis {
    fn set(&mut self, input: u32, output: u32) {
        self.spans.clear();
        self.weights.clear();
        let ratio = input as f32 / output as f32;
        let support = ratio.max(1.);
        for out in 0..output {
            let center = (out as f32 + 0.5) * ratio;
            let first = ((center - support).floor() as usize).min(input as usize - 1);
            let end = ((center + support).ceil() as usize).clamp(first + 1, input as usize);
            let offset = self.weights.len();
            self.spans.push((first, offset));
            for i in first..end {
                self.weights
                    .push((1. - ((i as f32 - (center - 0.5)) / support).abs()).max(0.));
            }
            let weights = &mut self.weights[offset..];
            let total: f32 = weights.iter().sum();
            weights.iter_mut().for_each(|v| *v /= total);
        }
        self.spans.push((0, self.weights.len()));
    }
    fn taps(&self, out: usize) -> (usize, &[f32]) {
        let (first, start) = self.spans[out];
        (first, &self.weights[start..self.spans[out + 1].1])
    }
}

fn pack([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

impl SurfaceBlit {
    fn prepare(&mut self, key: (u32, u32, u32, u32)) {
        if self.key == key {
            return;
        }
        self.key = key;
        let (iw, ih, w, h) = key;
        if w < iw {
            self.triangle_x.set(iw, w);
            self.triangle_y.set(ih, h);
            self.filtered_row.resize(iw as usize * 3, 0.);
        } else if (iw, ih) != (w, h) {
            let nearest = |input: u32, output: u32| {
                let ratio = input as f32 / output as f32;
                (0..output)
                    .map(move |i| (((i as f32 + 0.5) * ratio) as usize).min(input as usize - 1))
            };
            self.nearest_x.clear();
            self.nearest_x.extend(nearest(iw, w));
            self.nearest_y.clear();
            self.nearest_y.extend(nearest(ih, h));
        }
    }

    pub(crate) fn paint(
        &mut self,
        src: &RgbImage,
        dst: &mut [u32],
        stride: usize,
        view: (u32, u32, u32, u32),
    ) {
        let (l, t, w, h) = view;
        let (iw, ih) = src.dimensions();
        self.prepare((iw, ih, w, h));
        let (left, top, width, height) = (l as usize, t as usize, w as usize, h as usize);
        let (above, rest) = dst.split_at_mut(top * stride);
        let (viewport, below) = rest.split_at_mut(height * stride);
        above.fill(MATTE);
        below.fill(MATTE);
        for (y, row) in viewport.chunks_exact_mut(stride).enumerate() {
            let (bar, rest) = row.split_at_mut(left);
            let (out, other_bar) = rest.split_at_mut(width);
            bar.fill(MATTE);
            other_bar.fill(MATTE);
            if (iw, ih) == (w, h) {
                let pixels = src.as_raw().as_chunks::<3>().0;
                for (dst, &rgb) in out.iter_mut().zip(&pixels[y * width..(y + 1) * width]) {
                    *dst = pack(rgb);
                }
            } else if w >= iw {
                let start = self.nearest_y[y] * iw as usize;
                let scan = &src.as_raw().as_chunks::<3>().0[start..start + iw as usize];
                for (dst, &x) in out.iter_mut().zip(&self.nearest_x) {
                    *dst = pack(scan[x]);
                }
            } else {
                // Match the original vertical-then-horizontal triangle and rounding,
                // retaining one intermediate scanline instead of a float framebuffer.
                let (first, weights) = self.triangle_y.taps(y);
                self.filtered_row.fill(0.);
                let stride = self.filtered_row.len();
                for (i, &weight) in weights.iter().enumerate() {
                    let start = (first + i) * stride;
                    for (sum, &byte) in self
                        .filtered_row
                        .iter_mut()
                        .zip(&src.as_raw()[start..start + stride])
                    {
                        *sum += f32::from(byte) * weight;
                    }
                }
                let scan = self.filtered_row.as_chunks::<3>().0;
                for (x, dst) in out.iter_mut().enumerate() {
                    let (first, weights) = self.triangle_x.taps(x);
                    let mut rgb = [0.; 3];
                    for (&p, &weight) in scan[first..first + weights.len()].iter().zip(weights) {
                        for (sum, channel) in rgb.iter_mut().zip(p) {
                            *sum += channel * weight;
                        }
                    }
                    *dst = pack(rgb.map(|v| v.round() as u8));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{imageops, Rgb};

    // Previous window painter is the pixel oracle, independent of this implementation.
    fn reference(src: &RgbImage, dst: &mut [u32], stride: usize, view: (u32, u32, u32, u32)) {
        let (l, t, w, h) = view;
        dst.fill(MATTE);
        let scaled;
        let img = if src.dimensions() == (w, h) {
            src
        } else {
            let filter = if w < src.width() {
                imageops::FilterType::Triangle
            } else {
                imageops::FilterType::Nearest
            };
            scaled = imageops::resize(src, w, h, filter);
            &scaled
        };
        for (y, row) in img.rows().enumerate() {
            let start = (y + t as usize) * stride + l as usize;
            for (out, &Rgb([r, g, b])) in dst[start..start + w as usize].iter_mut().zip(row) {
                *out = u32::from_be_bytes([0, r, g, b]);
            }
        }
    }

    fn fixture(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            Rgb([(x * 31 + y * 9) as u8, (y * 37 + x) as u8, (x ^ y) as u8])
        })
    }

    #[test]
    fn paints_the_previous_painters_exact_pixels_including_the_matte() {
        let src = fixture(29, 17);
        let mut painter = SurfaceBlit::default();
        // odd and exact scales, repeated and non-repeated rows, 1px and both matte orientations
        for (w, h, l, t) in [
            (29, 17, 0, 0),
            (58, 34, 2, 0),
            (81, 47, 0, 4),
            (41, 24, 1, 2),
            (17, 10, 0, 2),
            (1, 1, 2, 3),
        ] {
            let sw = (w + 2 * l + 1) as usize;
            let mut actual = vec![0xffffffff; sw * (h + 2 * t + 1) as usize];
            let mut expected = actual.clone();
            reference(&src, &mut expected, sw, (l, t, w, h));
            painter.paint(&src, &mut actual, sw, (l, t, w, h));
            assert_eq!(actual, expected, "viewport {w}x{h}");
        }
    }

    #[test]
    #[ignore = "manual release-mode CPU timing; does not need a display"]
    fn compare_surface_transfer_time() {
        use std::hint::black_box;
        let src = fixture(1120, 764);
        for (sw, sh, w, h) in [
            (3024, 1964, 2879, 1964),
            (1440, 900, 1319, 900),
            (720, 480, 704, 480),
        ] {
            let mut dst = vec![0; sw as usize * sh as usize];
            let mut painter = SurfaceBlit::default();
            let view = ((sw - w) / 2, (sh - h) / 2, w, h);
            {
                let mut expected = dst.clone();
                reference(&src, &mut expected, sw as usize, view);
                painter.paint(&src, &mut dst, sw as usize, view);
                assert!(dst == expected, "pixels differ at {sw}×{sh}");
            }
            let mut baseline = vec![];
            let mut changed = vec![];
            for i in 0..9 {
                for old in [i % 2 == 0, i % 2 != 0] {
                    let start = std::time::Instant::now();
                    if old {
                        reference(black_box(&src), black_box(&mut dst), sw as usize, view);
                    } else {
                        painter.paint(black_box(&src), black_box(&mut dst), sw as usize, view);
                    }
                    if i > 0 {
                        if old { &mut baseline } else { &mut changed }.push(start.elapsed());
                    }
                    black_box(&dst);
                }
            }
            baseline.sort_unstable();
            changed.sort_unstable();
            println!(
                "surface {sw}x{sh}: original {:?}, current {:?}",
                baseline[baseline.len() / 2],
                changed[changed.len() / 2]
            );
        }
    }
}
