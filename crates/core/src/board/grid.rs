use super::color::Rgba;

pub const BOLD: Rgba = Rgba { r: 0xdd, g: 0xdd, b: 0xdd, a: 255 };
pub const REGULAR: Rgba = Rgba { r: 0xe5, g: 0xe5, b: 0xe5, a: 255 };

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLine {
    pub vertical: bool,
    pub pos: f64,
    pub width: f64,
    pub start: f64,
    pub end: f64,
    pub bold: bool,
    pub dash: Option<[f64; 2]>,
}

pub fn grid_lines(grid_size: f64, grid_step: f64, scroll_x: f64, scroll_y: f64, zoom: f64, width: f64, height: f64, scale: f64) -> Vec<GridLine> {
    if !(grid_size > 0. && zoom > 0. && scale > 0.) { return vec![]; }
    let (width, height) = (width / zoom, height / zoom);
    let offset_x = (scroll_x % grid_size) - grid_size;
    let offset_y = (scroll_y % grid_size) - grid_size;
    let actual_grid_size = grid_size * zoom;
    let space_width = 1. / zoom;
    let device_pixels = zoom * scale;
    let snap = |position: f64, max_width: f64| -> (f64, f64) {
        let w = scale.min(max_width * device_pixels);
        if w < 1. { return (position, w / device_pixels); }
        let whole = js_round(w);
        let center = if whole % 2. != 0. { 0.5 } else { 0. };
        ((js_round(position * device_pixels - center) + center) / device_pixels, whole / device_pixels)
    };
    let mut out = vec![];
    let mut push = |vertical: bool, at: f64, scroll: f64, from: f64, to: f64| {
        let bold = grid_step > 1. && js_round(at - scroll) % (grid_step * grid_size) == 0.;
        if !bold && actual_grid_size < 10. { return; }
        let (position, line_width) = snap(at, if bold { 4. } else { 1. });
        let dash = (!bold).then_some([line_width * 3. * zoom, (space_width + (line_width + space_width)) * zoom]);
        out.push(GridLine { vertical, pos: position * zoom, width: line_width * zoom, start: from * zoom, end: to * zoom, bold, dash });
    };
    let mut x = offset_x;
    while x < offset_x + width + grid_size * 2. {
        push(true, x, scroll_x, offset_y - grid_size, (offset_y + height + grid_size * 2.).ceil());
        x += grid_size;
    }
    let mut y = offset_y;
    while y < offset_y + height + grid_size * 2. {
        push(false, y, scroll_y, offset_x - grid_size, (offset_x + width + grid_size * 2.).ceil());
        y += grid_size;
    }
    out
}

fn js_round(v: f64) -> f64 { (v + 0.5).floor() }

pub fn dash_coverage(i: usize, dash: f64, gap: f64) -> f64 {
    let period = dash + gap;
    if period <= 0. { return 1.; }
    let (a, b) = (i as f64, i as f64 + 1.);
    let mut k = (a / period).floor();
    let mut c = 0.;
    while k * period < b {
        let (s, e) = (k * period, k * period + dash);
        c += (e.min(b) - s.max(a)).max(0.);
        k += 1.;
    }
    c.min(1.)
}
