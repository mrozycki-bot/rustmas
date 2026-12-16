//! The size of a JPEG picture, from its header: the core checks that what the web view says about
//! a picture is true, because the driver compares sizes to notice another camera.

/// Width and height of a baseline or progressive JPEG.
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        // Fill bytes before a marker.
        while *bytes.get(at)? == 0xFF && *bytes.get(at + 1)? == 0xFF {
            at += 1;
        }
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        at += 2;
        match marker {
            // Without a length.
            0x01 | 0xD0..=0xD8 => continue,
            // The end, or the data: there was no frame header before.
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        // Start of frame: not the tables (C4 DHT, C8 JPG, CC DAC).
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let height = u16::from_be_bytes([*bytes.get(at + 3)?, *bytes.get(at + 4)?]);
            let width = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            return Some((width.into(), height.into()));
        }
        at += length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header with a comment segment, then the frame.
    fn jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xFE, 0x00, 0x04, b'h', b'i'];
        bytes.extend([0xFF, 0xC0, 0x00, 0x11, 8]);
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        bytes.extend([0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        bytes
    }

    #[test]
    fn the_size_is_read_from_the_frame_header() {
        assert_eq!(size(&jpeg(1920, 1080)), Some((1920, 1080)));
        assert_eq!(size(&jpeg(3, 65535)), Some((3, 65535)));
    }

    #[test]
    fn what_is_not_a_jpeg_has_no_size() {
        assert_eq!(size(b""), None);
        assert_eq!(size(b"\x89PNG\r\n"), None);
        // Cut off in the header.
        assert_eq!(size(&jpeg(10, 10)[..14]), None);
        // The data starts before any frame header.
        assert_eq!(size(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]), None);
    }
}
