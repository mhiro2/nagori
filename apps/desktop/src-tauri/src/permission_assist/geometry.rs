//! Where the permissions window goes beside System Settings. Pure, so it is
//! tested on every OS. Coordinates are global points with the origin at the
//! top-left of the primary display (Core Graphics; also Tauri's logical
//! position on macOS).

/// Built from the native window list, so only constructed on macOS (and in
/// the tests).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }

    fn intersection_area(&self, other: &Self) -> f64 {
        let w = self.right().min(other.right()) - self.x.max(other.x);
        let h = self.bottom().min(other.bottom()) - self.y.max(other.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }
}

/// Gap between System Settings and the permissions window.
const GAP: f64 = 8.0;
/// The list System Settings shows sits in roughly the right 70% of its
/// window; covering more than half of that would hide the drop target.
const LIST_START: f64 = 0.3;
const MAX_LIST_COVERED: f64 = 0.5;

/// Top-left for a `width`×`height` window docked beside `target`.
///
/// Tries the right side, then the left, each `GAP` away and top-aligned with
/// `target`, inside the work area of the screen holding most of `target`.
/// When neither side has room it overlaps the side with more room — unless
/// that would cover most of System Settings' list, in which case it returns
/// `None` and the window stays where the user put it.
pub(crate) fn dock_origin(
    target: Rect,
    width: f64,
    height: f64,
    work_areas: &[Rect],
) -> Option<(f64, f64)> {
    let area = work_areas
        .iter()
        .filter(|a| a.intersection_area(&target) > 0.0)
        .max_by(|a, b| {
            a.intersection_area(&target)
                .total_cmp(&b.intersection_area(&target))
        })?;
    let max_y = (area.bottom() - height).max(area.y);
    let y = target.y.clamp(area.y, max_y);

    let right = target.right() + GAP;
    if right + width <= area.right() {
        return Some((right, y));
    }
    let left = target.x - GAP - width;
    if left >= area.x {
        return Some((left, y));
    }

    let room_right = area.right() - target.right();
    let room_left = target.x - area.x;
    let x = if room_right >= room_left {
        (area.right() - width).max(area.x)
    } else {
        area.x
    };
    let list_x = target.width.mul_add(LIST_START, target.x);
    let list_width = target.right() - list_x;
    let covered = ((x + width).min(target.right()) - x.max(list_x)).max(0.0);
    if list_width > 0.0 && covered / list_width > MAX_LIST_COVERED {
        return None;
    }
    Some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f64 = 420.0;
    const H: f64 = 480.0;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// 1512×982 laptop screen with a 33pt menu bar.
    fn laptop() -> Rect {
        rect(0.0, 33.0, 1512.0, 949.0)
    }

    #[test]
    fn docks_on_the_right_with_a_gap_and_aligned_tops() {
        let target = rect(200.0, 120.0, 740.0, 625.0);
        assert_eq!(dock_origin(target, W, H, &[laptop()]), Some((948.0, 120.0)));
    }

    #[test]
    fn moves_to_the_left_when_the_right_has_no_room() {
        let target = rect(700.0, 120.0, 740.0, 625.0);
        assert_eq!(dock_origin(target, W, H, &[laptop()]), Some((272.0, 120.0)));
    }

    #[test]
    fn overlaps_the_roomier_side_when_neither_side_fits() {
        // 1100pt wide screen: no side has 428pt free next to a 740pt window.
        // Right has 260pt, left 100pt, so the window sits at the right edge,
        // covering 160 of the list's 518pt.
        let narrow = rect(0.0, 25.0, 1100.0, 800.0);
        let target = rect(100.0, 100.0, 740.0, 600.0);
        assert_eq!(dock_origin(target, W, H, &[narrow]), Some((680.0, 100.0)));
    }

    #[test]
    fn stays_put_rather_than_hiding_most_of_the_list() {
        // System Settings fills a 1000pt screen; overlapping either side would
        // cover 370 of the list's 630pt.
        let small = rect(0.0, 25.0, 1000.0, 800.0);
        let target = rect(50.0, 100.0, 900.0, 600.0);
        assert_eq!(dock_origin(target, W, H, &[small]), None);
    }

    #[test]
    fn keeps_the_window_inside_the_work_area_vertically() {
        // System Settings dragged so its top is under the menu bar line, and
        // another case where the window would run off the bottom.
        let high = rect(200.0, 10.0, 740.0, 625.0);
        assert_eq!(
            dock_origin(high, W, H, &[laptop()]).map(|p| p.1),
            Some(33.0)
        );
        let low = rect(200.0, 700.0, 740.0, 250.0);
        assert_eq!(
            dock_origin(low, W, H, &[laptop()]).map(|p| p.1),
            Some(982.0 - H)
        );
    }

    #[test]
    fn uses_the_screen_holding_most_of_system_settings_even_with_negative_coordinates() {
        // External screen to the left of and above the primary one, as seen in
        // the probe: System Settings at (-1317, 1484) relative to an origin
        // that puts the external screen at negative x.
        let external = rect(-1920.0, 1080.0, 1920.0, 1080.0);
        let target = rect(-1317.0, 1484.0, 740.0, 625.0);
        assert_eq!(
            dock_origin(target, W, H, &[laptop(), external]),
            Some((-569.0, 1484.0))
        );
    }

    #[test]
    fn gives_up_when_system_settings_is_on_no_known_screen() {
        let target = rect(5000.0, 5000.0, 740.0, 625.0);
        assert_eq!(dock_origin(target, W, H, &[laptop()]), None);
    }
}
