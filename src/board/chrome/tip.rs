use crate::ui::{TipExt, TipSide};

pub trait ExTip: TipExt {
    fn ex_tip(self, label: &str, keys: Option<&str>) -> Self { self.tip_label(text(label, keys), TipSide::Below) }
    fn ex_tip_up(self, label: &str, keys: Option<&str>) -> Self { self.tip_label(text(label, keys), TipSide::Above) }
}

impl<T: TipExt> ExTip for T {}

fn text(label: &str, keys: Option<&str>) -> String { match keys { Some(k) => format!("{label} — {k}"), None => label.to_string() } }
