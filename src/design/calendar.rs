use super::base::label;
use super::{Button, ButtonSize, Pointer, color, geo, space, text};
use gpui::{prelude::FluentBuilder, *};
use std::rc::Rc;

pub type Day = (i64, u32, u32);

fn from_days(days: i64) -> Day {
    let (y, m, d, ..) = fdl_core::time::civil((days * 86_400 - fdl_core::time::local_offset()).max(0) as u64);
    (y, m, d)
}

pub fn today() -> Day { let (y, m, d, ..) = fdl_core::time::civil(fdl_core::time::now()); (y, m, d) }

pub fn step(year: i64, month: u32, by: i32) -> (i64, u32) {
    let k = year * 12 + i64::from(month) - 1 + i64::from(by);
    (k.div_euclid(12), k.rem_euclid(12) as u32 + 1)
}

pub const W: f32 = space::S3 + 7. * space::S8 + space::S3;
pub const H: f32 = space::S3 + space::S8 + space::S3 + space::S5 + 6. * (space::S2 + space::S8) + space::S3;

type Pick = Rc<dyn Fn(Day, &mut Window, &mut App)>;
type Nav = Rc<dyn Fn(i64, u32, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Calendar {
    id: SharedString,
    month: (i64, u32),
    selected: Option<Day>,
    on_pick: Option<Pick>,
    on_month: Option<Nav>,
    monday: bool,
}

impl Calendar {
    pub fn new(id: impl Into<SharedString>, year: i64, month: u32) -> Self {
        Self { id: id.into(), month: (year, month), selected: None, on_pick: None, on_month: None, monday: false }
    }
    pub fn selected(mut self, d: Option<Day>) -> Self { self.selected = d; self }
    pub fn monday_first(mut self) -> Self { self.monday = true; self }
    pub fn on_pick(mut self, f: impl Fn(Day, &mut Window, &mut App) + 'static) -> Self { self.on_pick = Some(Rc::new(f)); self }
    pub fn on_month(mut self, f: impl Fn(i64, u32, &mut Window, &mut App) + 'static) -> Self { self.on_month = Some(Rc::new(f)); self }
}

impl RenderOnce for Calendar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (vy, vm) = self.month;
        let today = today();
        let first = fdl_core::time::days_from_civil(vy, vm, 1);
        let lead = if self.monday { fdl_core::time::weekday(vy, vm, 1) } else { (fdl_core::time::weekday(vy, vm, 1) + 1) % 7 };
        let start = first - i64::from(lead);
        let id = self.id.clone();
        let arrow = |key: &str, glyph: &'static str, by: i32| {
            let nav = self.on_month.clone();
            Button::outline(SharedString::from(format!("{id}-{key}"))).sized(ButtonSize::Tool).icon(glyph)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| { cx.stop_propagation(); let (y, m) = step(vy, vm, by); if let Some(f) = &nav { f(y, m, window, cx) } })
        };
        let g = geo();
        let m_name = month_name(vm);
        let caption = div().relative().h(px(space::S8)).flex().items_center().justify_center()
            .child(div().text_size(px(g.text)).font_weight(FontWeight::MEDIUM).font_features(text::tabular_nums()).text_color(color::foreground()).child(label(crate::localized_format!("{vy}年 {vm}月", "{m_name} {vy}").into()).optical()))
            .child(div().absolute().left_0().child(arrow("prev", "chevron-left", -1)))
            .child(div().absolute().right_0().child(arrow("next", "chevron-right", 1)));
        let shift = usize::from(self.monday);
        let heads = ["日", "一", "二", "三", "四", "五", "六"];
        let mut grid = div().mt(px(space::S3)).flex().flex_col().gap(px(space::S2)).font_features(text::tabular_nums())
            .child(div().flex().children((0..7).map(|i| div().w(px(space::S8)).flex().justify_center().text_size(px(g.text_xs)).text_color(color::muted_foreground())
                .h(px(space::S5)).items_center().child(label(crate::settings::text(heads[(i + shift) % 7]).into()).optical()))));
        for w in 0..6 {
            let mut row = div().flex();
            for c in 0..7 {
                let day = from_days(start + w * 7 + c);
                let (on, now, outside) = (self.selected == Some(day), day == today, (day.0, day.1) != (vy, vm));
                let pick = self.on_pick.clone();
                row = row.child(div().id(SharedString::from(format!("{id}-{}-{}-{}", day.0, day.1, day.2))).size(px(space::S8)).flex().items_center().justify_center()
                    .rounded(px(g.button_r)).text_size(px(g.text)).cursor_control()
                    .text_color(if on { color::primary_foreground() } else if outside { color::muted_foreground() } else { color::foreground() })
                    .when(on, |d| d.bg(color::primary()))
                    .when(now && !on, |d| d.bg(color::accent()).text_color(color::accent_foreground()))
                    .when(!on, |d| d.hover(|s| s.bg(color::accent())))
                    .child(label(day.2.to_string().into()).optical())
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| { cx.stop_propagation(); if let Some(f) = &pick { f(day, window, cx) } }));
            }
            grid = grid.child(row);
        }
        div().id(self.id).p(px(space::S3)).flex().flex_col().child(caption).child(grid)
    }
}

fn month_name(m: u32) -> &'static str {
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][(m.clamp(1, 12) - 1) as usize]
}
