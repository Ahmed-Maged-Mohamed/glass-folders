use crate::config::{CardScale, GridLayout};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SetWindowLongPtrW, SetWindowPos, GWLP_HWNDPARENT, HWND_BOTTOM, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    Right,
    Bottom,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardHit {
    Item(usize),
    Overflow,
    EmptySlot,
    Background,
    Title,
}

#[derive(Debug, Clone, Copy)]
pub struct CardMetrics {
    pub card_w: f32,
    pub card_h: f32,
    pub label_gap: f32,
    pub label_h: f32,
    pub total_w: f32,
    pub total_h: f32,
    pub padding: f32,
    pub tile_gap: f32,
    pub tile_w: f32,
    pub tile_h: f32,
    pub cols: u32,
    pub rows: u32,
}

impl CardMetrics {
    /// Computes mobile-style consistent card unit dimensions in DIPs, or uses
    /// an explicit `custom_size` when the user has freely resized the folder.
    #[cfg(test)]
    pub fn compute(grid: GridLayout, scale: CardScale) -> Self {
        Self::compute_with_size(grid, scale, None)
    }

    pub fn compute_with_size(
        grid: GridLayout,
        scale: CardScale,
        custom_size: Option<(f32, f32)>,
    ) -> Self {
        let unit = scale.base_unit_dip();
        let unit_gap = 16.0;
        let cols = grid.cols.max(1);
        let rows = grid.rows.max(1);

        let (card_w, card_h) = if let Some((cw, ch)) = custom_size {
            (cw.clamp(64.0, 960.0), ch.clamp(56.0, 720.0))
        } else if cols <= 3 && rows <= 3 {
            (unit, unit)
        } else if cols > 3 && rows <= 2 {
            (unit * 2.0 + unit_gap, unit)
        } else if rows > 3 && cols <= 2 {
            (unit, unit * 2.0 + unit_gap)
        } else {
            let wf = (cols as f32 / 3.0).max(1.0);
            let hf = (rows as f32 / 3.0).max(1.0);
            (unit * wf, unit * hf)
        };

        let min_dim = card_w.min(card_h);
        let padding = if min_dim < 96.0 {
            6.0
        } else if cols >= 3 || rows >= 3 {
            (min_dim * 0.058).round().clamp(6.0, 14.0)
        } else {
            (min_dim * 0.072).round().clamp(7.0, 16.0)
        };
        let tile_gap = if min_dim < 96.0 {
            5.0
        } else if cols >= 3 || rows >= 3 {
            (min_dim * 0.036).round().clamp(4.0, 10.0)
        } else {
            (min_dim * 0.052).round().clamp(5.0, 12.0)
        };

        let inner_w = (card_w - padding * 2.0 - tile_gap * (cols as f32 - 1.0)).max(16.0);
        let inner_h = (card_h - padding * 2.0 - tile_gap * (rows as f32 - 1.0)).max(16.0);
        let tile_size = (inner_w / cols as f32).min(inner_h / rows as f32).max(16.0);

        let used_w = tile_size * cols as f32 + tile_gap * (cols as f32 - 1.0);
        let pad_x = (card_w - used_w) * 0.5;

        let label_gap = 6.0;
        let label_h = 26.0;

        Self {
            card_w,
            card_h,
            label_gap,
            label_h,
            total_w: card_w,
            total_h: card_h + label_gap + label_h,
            padding: pad_x,
            tile_gap,
            tile_w: tile_size,
            tile_h: tile_size,
            cols,
            rows,
        }
    }

    /// Automatically chooses a clean (cols, rows) grid for a freely resized card
    /// so dragging into a slim bar creates a 1×N icon dock, a wide rectangle becomes
    /// 2×4 / 2×5, etc.
    pub fn auto_grid_for_size(card_w: f32, card_h: f32) -> GridLayout {
        let min_dim = card_w.min(card_h);
        let target_cell = if min_dim <= 92.0 {
            (min_dim - 10.0).clamp(40.0, 64.0)
        } else if min_dim <= 155.0 {
            50.0
        } else {
            58.0
        };
        let cols = ((card_w - 10.0) / target_cell).floor().clamp(1.0, 10.0) as u32;
        let rows = ((card_h - 10.0) / target_cell).floor().clamp(1.0, 8.0) as u32;
        GridLayout { cols, rows }
    }

    pub fn hit_test_resize(&self, dip_x: f32, dip_y: f32) -> Option<ResizeHandle> {
        let edge = 18.0;
        let on_right = dip_x >= self.card_w - edge && dip_x <= self.card_w + 4.0;
        let on_bottom = dip_y >= self.card_h - edge && dip_y <= self.card_h + 6.0;
        if on_right && on_bottom {
            Some(ResizeHandle::BottomRight)
        } else if on_right && dip_y >= 10.0 && dip_y <= self.card_h - 10.0 {
            Some(ResizeHandle::Right)
        } else if on_bottom && dip_x >= 10.0 && dip_x <= self.card_w - 10.0 {
            Some(ResizeHandle::Bottom)
        } else {
            None
        }
    }

    pub fn slot_rect(&self, index: usize) -> RectF {
        let col = (index as u32) % self.cols;
        let row = (index as u32) / self.cols;
        let used_h = self.tile_h * self.rows as f32 + self.tile_gap * (self.rows as f32 - 1.0);
        let pad_y = (self.card_h - used_h) * 0.5;
        RectF {
            x: self.padding + col as f32 * (self.tile_w + self.tile_gap),
            y: pad_y + row as f32 * (self.tile_h + self.tile_gap),
            w: self.tile_w,
            h: self.tile_h,
        }
    }

    pub fn label_rect(&self) -> RectF {
        RectF {
            x: 0.0,
            y: self.card_h + self.label_gap,
            w: self.card_w,
            h: self.label_h,
        }
    }

    pub fn capacity(&self) -> usize {
        (self.cols * self.rows) as usize
    }

    pub fn has_overflow(&self, item_count: usize) -> bool {
        item_count > self.capacity()
    }

    pub fn hit_test(&self, dip_x: f32, dip_y: f32, item_count: usize) -> CardHit {
        if dip_y >= self.card_h {
            return CardHit::Title;
        }
        let cap = self.capacity();
        let overflow = self.has_overflow(item_count);
        for idx in 0..cap {
            if self.slot_rect(idx).contains(dip_x, dip_y) {
                if overflow && idx == cap - 1 {
                    return CardHit::Overflow;
                }
                if idx < item_count {
                    return CardHit::Item(idx);
                }
                return CardHit::EmptySlot;
            }
        }
        CardHit::Background
    }
}

pub fn snap_position(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    grid_size: i32,
    work_area: RECT,
) -> (i32, i32) {
    let snapped_x = if grid_size > 1 {
        ((x as f32 / grid_size as f32).round() as i32) * grid_size
    } else {
        x
    };
    let snapped_y = if grid_size > 1 {
        ((y as f32 / grid_size as f32).round() as i32) * grid_size
    } else {
        y
    };

    let max_x = (work_area.right - width).max(work_area.left);
    let max_y = (work_area.bottom - height).max(work_area.top);
    (
        snapped_x.clamp(work_area.left, max_x),
        snapped_y.clamp(work_area.top, max_y),
    )
}

pub fn work_area_for_point(x: i32, y: i32) -> RECT {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

/// Pins a top-level tool window to the desktop layer so it stays behind normal
/// windows and remains visible on Win+D (Show Desktop) on Windows 11.
pub fn pin_to_desktop(hwnd: HWND) {
    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), None) {
            if !progman.is_invalid() {
                SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, progman.0 as isize);
            }
        }
        let _ = SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn popup_reorder_index(
    px: f32,
    py: f32,
    cols: usize,
    item_count: usize,
    origin_x: f32,
    origin_y: f32,
    cell_w: f32,
    cell_h: f32,
    gap: f32,
) -> usize {
    if item_count == 0 || cols == 0 {
        return 0;
    }
    let rel_x = (px - origin_x).max(0.0);
    let rel_y = (py - origin_y).max(0.0);
    let col = ((rel_x / (cell_w + gap)).floor() as usize).min(cols - 1);
    let row = (rel_y / (cell_h + gap)).floor() as usize;
    (row * cols + col).min(item_count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_unit_sizing_matches_between_2x2_and_3x3() {
        let m2 = CardMetrics::compute(GridLayout::TWO_BY_TWO, CardScale::Medium);
        let m3 = CardMetrics::compute(GridLayout::THREE_BY_THREE, CardScale::Medium);
        let m24 = CardMetrics::compute(GridLayout::TWO_BY_FOUR, CardScale::Medium);

        assert_eq!(m2.card_w, m3.card_w);
        assert_eq!(m2.card_h, m3.card_h);
        assert!(m2.tile_w > m3.tile_w);
        assert!(m24.card_w > m2.card_w * 2.0);
        assert_eq!(m24.card_h, m2.card_h);
    }

    #[test]
    fn hit_test_detects_items_overflow_and_title() {
        let m = CardMetrics::compute(GridLayout::TWO_BY_TWO, CardScale::Medium);
        let s0 = m.slot_rect(0);
        let s3 = m.slot_rect(3);

        assert_eq!(m.hit_test(s0.x + 5.0, s0.y + 5.0, 5), CardHit::Item(0));
        assert_eq!(m.hit_test(s3.x + 5.0, s3.y + 5.0, 5), CardHit::Overflow);
        assert_eq!(m.hit_test(s3.x + 5.0, s3.y + 5.0, 4), CardHit::Item(3));
        assert_eq!(m.hit_test(s3.x + 5.0, s3.y + 5.0, 2), CardHit::EmptySlot);
        assert_eq!(m.hit_test(10.0, m.card_h + 10.0, 5), CardHit::Title);
    }

    #[test]
    fn snap_position_clamps_to_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(snap_position(23, 39, 200, 220, 16, work), (16, 32));
        assert_eq!(snap_position(-50, 2000, 200, 220, 16, work), (0, 820));
    }

    #[test]
    fn popup_reorder_index_clamps_properly() {
        assert_eq!(
            popup_reorder_index(120.0, 110.0, 4, 6, 20.0, 20.0, 80.0, 80.0, 10.0),
            5
        );
        assert_eq!(
            popup_reorder_index(25.0, 25.0, 4, 6, 20.0, 20.0, 80.0, 80.0, 10.0),
            0
        );
    }

    #[test]
    fn auto_grid_creates_slim_bars_and_rectangles() {
        let hbar = CardMetrics::auto_grid_for_size(320.0, 68.0);
        assert_eq!(hbar.rows, 1);
        assert!(hbar.cols >= 4);

        let vbar = CardMetrics::auto_grid_for_size(68.0, 320.0);
        assert_eq!(vbar.cols, 1);
        assert!(vbar.rows >= 4);

        let wide = CardMetrics::auto_grid_for_size(340.0, 150.0);
        assert_eq!(wide.rows, 2);
        assert!(wide.cols >= 5);
    }
}
