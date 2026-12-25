//! Reads a QR code from a camera picture.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

/// The text of the first code in a plane of brightness values. `None` for a picture without one,
/// or a plane too short for its size.
pub(crate) fn read(luma: &[u8], width: usize, height: usize, stride: usize) -> Option<String> {
    if width == 0 || height == 0 || stride < width {
        return None;
    }
    // The last row may end where the picture does, before the padding.
    if luma.len() < stride.checked_mul(height - 1)?.checked_add(width)? {
        return None;
    }
    let mut picture = rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| {
        luma.get(y * stride + x).copied().unwrap_or(255)
    });
    picture
        .detect_grids()
        .iter()
        .find_map(|grid| grid.decode().ok())
        .map(|(_, text)| text)
        .filter(|text| !text.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::read;

    /// A camera picture of a code: rows padded to `stride`, the last one cut where it ends.
    fn picture(text: &str, width: usize, height: usize, stride: usize, turned: bool) -> Vec<u8> {
        let code = qrcode::QrCode::new(text).unwrap();
        let (side, cell) = (code.width(), 6);
        let (left, top) = ((width - side * cell) / 2, (height - side * cell) / 2);
        let mut luma = vec![190; stride * (height - 1) + width];
        for y in 0..side * cell {
            for x in 0..side * cell {
                let (column, row) = (x / cell, y / cell);
                let place = if turned {
                    (row, side - 1 - column)
                } else {
                    (column, row)
                };
                let dark = code[place] == qrcode::Color::Dark;
                luma[(top + y) * stride + left + x] = if dark { 40 } else { 215 };
            }
        }
        luma
    }

    #[test]
    fn reads_a_code_from_a_padded_and_turned_picture() {
        let text = "0123456789abcdef0123456789abcdef";
        for turned in [false, true] {
            let luma = picture(text, 640, 480, 704, turned);
            assert_eq!(read(&luma, 640, 480, 704).as_deref(), Some(text));
        }
    }

    #[test]
    fn refuses_a_plane_that_is_too_short() {
        assert_eq!(read(&[0; 10], 4, 4, 4), None);
        assert_eq!(read(&[], 0, 0, 0), None);
        assert_eq!(read(&[0; 64], 8, 8, 4), None);
        assert_eq!(read(&[200; 64 * 64], 64, 64, 64), None);
    }
}
