use crate::model::{Block, BlockKind};

pub const MIN_WIDTH: f32 = 32.;

pub fn wanted_width(width: Option<f32>, share: Option<f32>, column: f32, in_row: bool) -> Option<f32> {
    if in_row { return Some(column) }
    match share.filter(|s| *s > 0. && *s <= 1.) {
        Some(s) => Some((column * s).round()),
        None => width.filter(|w| *w > 0.),
    }
}

pub fn shown_width(width: Option<f32>, share: Option<f32>, natural: Option<f32>, column: f32, in_row: bool) -> Option<f32> {
    let w = wanted_width(width, share, column, in_row).or(natural.filter(|n| *n > 0.))?;
    Some(w.clamp(MIN_WIDTH, column.max(MIN_WIDTH)))
}

pub fn picture_row(grid: &Block) -> bool {
    matches!(grid.kind, BlockKind::Grid)
        && grid.children.len() >= 2
        && grid.children.iter().all(|c| matches!(c.kind, BlockKind::Column { .. })
            && !c.children.is_empty()
            && c.children.iter().all(|b| matches!(b.kind, BlockKind::Image { .. })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RichText;

    fn pic() -> Block {
        Block::new(BlockKind::Image { src_kind: "src".into(), src: "a.png".into(), width: None, height: None, caption: None, crop: None, share: None }, RichText::default())
    }
    fn col(children: Vec<Block>) -> Block { Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default()).with_children(children) }

    #[test]
    fn a_share_follows_the_column_where_pixels_do_not() {
        assert_eq!(shown_width(Some(360.), Some(0.5), Some(1600.), 720., false), Some(360.));
        assert_eq!(shown_width(Some(360.), Some(0.5), Some(1600.), 360., false), Some(180.));
        assert_eq!(shown_width(Some(360.), Some(0.5), Some(1600.), 1000., false), Some(500.));
        assert_eq!(shown_width(Some(360.), None, Some(1600.), 1000., false), Some(360.));
        assert_eq!(shown_width(Some(360.), None, Some(1600.), 300., false), Some(300.));
        assert_eq!(shown_width(None, None, Some(200.), 720., false), Some(200.));
        assert_eq!(shown_width(None, None, Some(1600.), 720., false), Some(720.));
        assert_eq!(shown_width(None, None, None, 720., false), None);
        assert_eq!(shown_width(Some(300.), Some(0.), None, 720., false), Some(300.));
        assert_eq!(shown_width(Some(300.), Some(3.), None, 720., false), Some(300.));
        assert_eq!(shown_width(Some(300.), Some(0.01), None, 720., false), Some(MIN_WIDTH));
    }

    #[test]
    fn a_picture_in_a_row_fills_its_column() {
        assert_eq!(shown_width(Some(120.), Some(0.25), Some(1600.), 230., true), Some(230.));
        assert_eq!(shown_width(None, None, Some(40.), 230., true), Some(230.));
    }

    #[test]
    fn a_row_of_pictures_is_a_grid_of_pictures_only() {
        let grid = |cols: Vec<Block>| Block::new(BlockKind::Grid, RichText::default()).with_children(cols);
        assert!(picture_row(&grid(vec![col(vec![pic()]), col(vec![pic()])])));
        assert!(picture_row(&grid(vec![col(vec![pic(), pic()]), col(vec![pic()])])));
        assert!(!picture_row(&grid(vec![col(vec![pic()]), col(vec![Block::text("x")])])));
        assert!(!picture_row(&grid(vec![col(vec![pic()]), col(vec![])])));
        assert!(!picture_row(&grid(vec![col(vec![pic()])])));
        assert!(!picture_row(&col(vec![pic()])));
    }
}
