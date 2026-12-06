//! Local desktop control for the signed-in user.
//!
//! Screenshot, click, type, and a small key allowlist. Callers must already
//! have passed mode policy (Chat denies, Review asks, Full allows). This
//! module does not bypass that gate and does not read credentials.

use std::path::Path;

pub const TYPE_LIMIT: usize = 400;

const KEYS: &[&str] = &[
    "enter",
    "tab",
    "escape",
    "backspace",
    "space",
    "up",
    "down",
    "left",
    "right",
    "delete",
];

pub fn key_allowed(key: &str) -> bool {
    KEYS.iter().any(|name| name.eq_ignore_ascii_case(key.trim()))
}

pub fn check_type(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("text is empty".into());
    }
    if text.chars().count() > TYPE_LIMIT {
        return Err(format!("text longer than {TYPE_LIMIT} characters"));
    }
    if text.chars().any(|ch| ch.is_control() && ch != '\n' && ch != '\t') {
        return Err("control characters are not allowed".into());
    }
    Ok(())
}

/// Capture the primary screen into `dest` as a quarter-scale 24-bit BMP.
pub fn screenshot(dest: &Path) -> Result<(i32, i32), String> {
    #[cfg(windows)]
    {
        capture_primary(dest)
    }
    #[cfg(not(windows))]
    {
        let _ = dest;
        Err("computer use is implemented on Windows".into())
    }
}

pub fn click(x: i32, y: i32) -> Result<(), String> {
    #[cfg(windows)]
    {
        click_at(x, y)
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y);
        Err("computer use is implemented on Windows".into())
    }
}

pub fn type_text(text: &str) -> Result<(), String> {
    check_type(text)?;
    #[cfg(windows)]
    {
        type_unicode(text)
    }
    #[cfg(not(windows))]
    {
        Err("computer use is implemented on Windows".into())
    }
}

pub fn press_key(key: &str) -> Result<(), String> {
    if !key_allowed(key) {
        return Err(format!("key not allowed: {key}"));
    }
    #[cfg(windows)]
    {
        tap_key(key)
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

#[cfg(windows)]
fn capture_primary(dest: &Path) -> Result<(i32, i32), String> {
    use std::fs::File;
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, StretchBlt, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        if sw <= 0 || sh <= 0 {
            return Err("no primary screen".into());
        }
        let dw = (sw / 4).max(1);
        let dh = (sh / 4).max(1);
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return Err("GetDC failed".into());
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, dw, dh);
        if mem.is_null() || bmp.is_null() {
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            if !mem.is_null() {
                DeleteDC(mem);
            }
            ReleaseDC(std::ptr::null_mut(), screen);
            return Err("could not create a capture bitmap".into());
        }
        let old = SelectObject(mem, bmp);
        let stretched = StretchBlt(mem, 0, 0, dw, dh, screen, 0, 0, sw, sh, SRCCOPY);
        if stretched == 0 {
            let _ = BitBlt(mem, 0, 0, dw.min(sw), dh.min(sh), screen, 0, 0, SRCCOPY);
        }
        let stride = ((dw * 3 + 3) / 4) * 4;
        let mut pixels = vec![0u8; (stride * dh) as usize];
        let mut header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: dw,
            biHeight: dh,
            biPlanes: 1,
            biBitCount: 24,
            biCompression: BI_RGB as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let rows = GetDIBits(
            mem,
            bmp,
            0,
            dh as u32,
            pixels.as_mut_ptr().cast(),
            std::ptr::addr_of_mut!(header).cast(),
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if rows == 0 {
            return Err("GetDIBits failed".into());
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = File::create(dest).map_err(|e| e.to_string())?;
        write_bmp(&mut file, dw, dh, &pixels, stride).map_err(|e| e.to_string())?;
        Ok((dw, dh))
    }
}

fn write_bmp(file: &mut impl std::io::Write, width: i32, height: i32, pixels: &[u8], stride: i32) -> std::io::Result<()> {
    let image_size = (stride * height) as u32;
    let offset = 54u32;
    let file_size = offset + image_size;
    let mut header = [0u8; 54];
    header[0] = b'B';
    header[1] = b'M';
    header[2..6].copy_from_slice(&file_size.to_le_bytes());
    header[10..14].copy_from_slice(&offset.to_le_bytes());
    header[14..18].copy_from_slice(&40u32.to_le_bytes());
    header[18..22].copy_from_slice(&width.to_le_bytes());
    header[22..26].copy_from_slice(&height.to_le_bytes());
    header[26..28].copy_from_slice(&1u16.to_le_bytes());
    header[28..30].copy_from_slice(&24u16.to_le_bytes());
    header[34..38].copy_from_slice(&image_size.to_le_bytes());
    file.write_all(&header)?;
    let need = image_size as usize;
    if pixels.len() >= need {
        file.write_all(&pixels[..need])?;
    } else {
        file.write_all(pixels)?;
        file.write_all(&vec![0u8; need - pixels.len()])?;
    }
    Ok(())
}

#[cfg(windows)]
fn click_at(x: i32, y: i32) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        mouse_event, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SetCursorPos, SM_CXSCREEN, SM_CYSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        if x < vx || y < vy || x >= vx + sw || y >= vy + sh {
            return Err("click is outside the primary screen".into());
        }
        if SetCursorPos(x, y) == 0 {
            return Err("SetCursorPos failed".into());
        }
        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
    }
    Ok(())
}

#[cfg(windows)]
fn type_unicode(text: &str) -> Result<(), String> {
    for ch in text.chars() {
        let unit = if ch == '\n' { '\r' } else { ch };
        if unit == '\t' {
            press_key("tab")?;
            continue;
        }
        let code = unit as u16;
        send_unicode(code, false)?;
        send_unicode(code, true)?;
    }
    Ok(())
}

#[cfg(windows)]
fn send_unicode(scan: u16, up: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    };
    let flags = if up {
        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
    } else {
        KEYEVENTF_UNICODE
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    if sent == 0 {
        Err("SendInput failed".into())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn tap_key(key: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, KEYEVENTF_KEYUP, VK_BACK, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN,
        VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
    };
    let vk = match key.to_ascii_lowercase().as_str() {
        "enter" => VK_RETURN,
        "tab" => VK_TAB,
        "escape" => VK_ESCAPE,
        "backspace" => VK_BACK,
        "space" => VK_SPACE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "delete" => VK_DELETE,
        _ => return Err(format!("key not allowed: {key}")),
    };
    unsafe {
        keybd_event(vk as u8, 0, 0, 0);
        keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_limit_and_keys() {
        assert!(check_type("hello").is_ok());
        assert!(check_type("").is_err());
        assert!(check_type("a\nb").is_ok());
        assert!(check_type("a\u{0001}").is_err());
        assert!(key_allowed("Enter"));
        assert!(!key_allowed("win"));
        assert!(!key_allowed("alt"));
    }
}
