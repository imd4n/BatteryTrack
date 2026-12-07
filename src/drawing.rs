//! Small GDI wrappers used by the custom-painted window.
//!
//! The original used GDI+ (`SmoothingMode.AntiAlias` and `GraphicsPath`). GDI
//! has no vector anti-aliasing, so shapes are drawn with plain pens/brushes;
//! the translucent theme fills are pre-blended in `model::Theme`.

use windows::Win32::{
    Foundation::{COLORREF, HGDIOBJ, POINT, RECT, SIZE},
    Graphics::Gdi::{
        CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, Ellipse, FillRect,
        GetTextExtentPoint32W, LineTo, MoveToEx, Polygon, RoundRect, SelectObject, SetBkMode,
        SetTextColor, TextOutW, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
        DEFAULT_PITCH, FW_BOLD, FW_NORMAL, OUT_TT_PRECIS, PS_SOLID, TRANSPARENT,
    },
};
use windows::core::w;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub struct Fonts {
    pub small: windows::Win32::Graphics::Gdi::HFONT,
    pub normal: windows::Win32::Graphics::Gdi::HFONT,
    pub bold: windows::Win32::Graphics::Gdi::HFONT,
}

impl Fonts {
    /// Point sizes are converted at 96 dpi, matching the 9/10/11 pt fonts in
    /// the original. `AutoScaleMode.None` means pixel coordinates throughout.
    pub fn new() -> Self {
        unsafe {
            Self {
                small: create_font(12, FW_NORMAL),
                normal: create_font(13, FW_NORMAL),
                bold: create_font(15, FW_BOLD),
            }
        }
    }
}

unsafe fn create_font(
    height: i32,
    weight: windows::Win32::Graphics::Gdi::FONT_WEIGHT,
) -> windows::Win32::Graphics::Gdi::HFONT {
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            DEFAULT_PITCH,
            w!("Segoe UI"),
        )
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.small.0));
            let _ = DeleteObject(HGDIOBJ(self.normal.0));
            let _ = DeleteObject(HGDIOBJ(self.bold.0));
        }
    }
}

pub struct Painter<'a> {
    pub hdc: windows::Win32::Graphics::Gdi::HDC,
    pub fonts: &'a Fonts,
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Painter<'_> {
    pub unsafe fn fill_rect(&self, rect: RECT, color: u32) {
        unsafe {
            let brush = CreateSolidBrush(COLORREF(color));
            FillRect(self.hdc, &rect, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    }

    pub unsafe fn line(&self, x1: i32, y1: i32, x2: i32, y2: i32, color: u32, width: u32) {
        unsafe {
            let pen = CreatePen(PS_SOLID, width as i32, COLORREF(color));
            let old = SelectObject(self.hdc, HGDIOBJ(pen.0));
            MoveToEx(self.hdc, x1, y1, None);
            LineTo(self.hdc, x2, y2);
            SelectObject(self.hdc, old);
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }

    pub unsafe fn lines(&self, points: &[POINT], color: u32, width: u32) {
        if points.len() < 2 {
            return;
        }
        unsafe {
            let pen = CreatePen(PS_SOLID, width as i32, COLORREF(color));
            let old = SelectObject(self.hdc, HGDIOBJ(pen.0));
            MoveToEx(self.hdc, points[0].x, points[0].y, None);
            for point in &points[1..] {
                LineTo(self.hdc, point.x, point.y);
            }
            SelectObject(self.hdc, old);
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }

    pub unsafe fn polygon(&self, points: &[POINT], color: u32) {
        if points.len() < 3 {
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(COLORREF(color));
            let old = SelectObject(self.hdc, HGDIOBJ(brush.0));
            Polygon(self.hdc, points);
            SelectObject(self.hdc, old);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    }

    pub unsafe fn ellipse(&self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        unsafe {
            let brush = CreateSolidBrush(COLORREF(color));
            let old = SelectObject(self.hdc, HGDIOBJ(brush.0));
            Ellipse(self.hdc, x, y, x + width, y + height);
            SelectObject(self.hdc, old);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    }

    pub unsafe fn rounded_box(&self, rect: RECT, radius: i32, fill: u32, border: u32) {
        unsafe {
            let brush = CreateSolidBrush(COLORREF(fill));
            let pen = CreatePen(PS_SOLID, 1, COLORREF(border));
            let old_brush = SelectObject(self.hdc, HGDIOBJ(brush.0));
            let old_pen = SelectObject(self.hdc, HGDIOBJ(pen.0));
            let diameter = radius * 2;
            RoundRect(
                self.hdc,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                diameter,
                diameter,
            );
            SelectObject(self.hdc, old_brush);
            SelectObject(self.hdc, old_pen);
            let _ = DeleteObject(HGDIOBJ(brush.0));
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }

    pub unsafe fn measure(&self, text: &str, font: windows::Win32::Graphics::Gdi::HFONT) -> SIZE {
        unsafe {
            let chars = wide(text);
            let old = SelectObject(self.hdc, HGDIOBJ(font.0));
            let mut size = SIZE::default();
            GetTextExtentPoint32W(self.hdc, &chars, &mut size);
            SelectObject(self.hdc, old);
            size
        }
    }

    pub unsafe fn font_height(&self, font: windows::Win32::Graphics::Gdi::HFONT) -> i32 {
        self.measure("Hg", font).cy
    }

    pub unsafe fn text(
        &self,
        text: &str,
        x: i32,
        y: i32,
        color: u32,
        font: windows::Win32::Graphics::Gdi::HFONT,
        align: Align,
    ) {
        unsafe {
            let chars = wide(text);
            let extent = self.measure(text, font);
            let x = match align {
                Align::Left => x,
                Align::Center => x - extent.cx / 2,
                Align::Right => x - extent.cx,
            };
            let old_font = SelectObject(self.hdc, HGDIOBJ(font.0));
            let old_color = SetTextColor(self.hdc, COLORREF(color));
            SetBkMode(self.hdc, TRANSPARENT);
            TextOutW(self.hdc, x, y, &chars);
            SetTextColor(self.hdc, old_color);
            SelectObject(self.hdc, old_font);
        }
    }
}

pub fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub fn intersects(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}
