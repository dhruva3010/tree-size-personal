//! Conversion between Windows file names (UTF-16 that may contain unpaired
//! surrogates) and WTF-8 bytes, which is how names are stored in the tree.
//!
//! WTF-8 is UTF-8 that also allows a lone surrogate to be written as a three
//! byte sequence. Storing names this way costs one byte per character for the
//! common ASCII case and still round-trips every name Windows allows.

/// Appends `wide` to `out` as WTF-8.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn push_wtf8(out: &mut Vec<u8>, wide: &[u16]) {
    if wide.iter().all(|&u| u < 0x80) {
        out.extend(wide.iter().map(|&u| u as u8));
        return;
    }
    for unit in char::decode_utf16(wide.iter().copied()) {
        match unit {
            Ok(c) => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Err(e) => {
                let s = u32::from(e.unpaired_surrogate());
                out.extend_from_slice(&[
                    0xE0 | (s >> 12) as u8,
                    0x80 | ((s >> 6) & 0x3F) as u8,
                    0x80 | (s & 0x3F) as u8,
                ]);
            }
        }
    }
}

/// Appends the UTF-16 form of the WTF-8 `bytes` to `out`.
///
/// `bytes` is expected to come from [`push_wtf8`]. Malformed input does not
/// panic; missing continuation bytes are read as zero.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn push_utf16(out: &mut Vec<u16>, bytes: &[u8]) {
    let at = |i: usize| u32::from(bytes.get(i).copied().unwrap_or(0) & 0x3F);
    let mut i = 0;
    while i < bytes.len() {
        let b0 = u32::from(bytes[i]);
        let (cp, len) = if b0 < 0x80 {
            (b0, 1)
        } else if b0 < 0xE0 {
            (((b0 & 0x1F) << 6) | at(i + 1), 2)
        } else if b0 < 0xF0 {
            (((b0 & 0x0F) << 12) | (at(i + 1) << 6) | at(i + 2), 3)
        } else {
            (
                ((b0 & 0x07) << 18) | (at(i + 1) << 12) | (at(i + 2) << 6) | at(i + 3),
                4,
            )
        };
        i += len;
        if cp >= 0x1_0000 {
            let c = cp - 0x1_0000;
            out.push(0xD800 + (c >> 10) as u16);
            out.push(0xDC00 + (c & 0x3FF) as u16);
        } else {
            out.push(cp as u16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(wide: &[u16]) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_wtf8(&mut bytes, wide);
        let mut back = Vec::new();
        push_utf16(&mut back, &bytes);
        assert_eq!(back, wide, "round trip of {wide:04x?}");
        bytes
    }

    #[test]
    fn ascii_is_stored_as_is() {
        let wide: Vec<u16> = "report-2024.txt".encode_utf16().collect();
        assert_eq!(round_trip(&wide), b"report-2024.txt");
    }

    #[test]
    fn valid_unicode_matches_utf8() {
        for s in [
            "Übersicht",
            "日本語のファイル",
            "emoji 😀 name",
            "ελληνικά.pdf",
        ] {
            let wide: Vec<u16> = s.encode_utf16().collect();
            assert_eq!(round_trip(&wide), s.as_bytes());
        }
    }

    #[test]
    fn unpaired_surrogates_survive() {
        round_trip(&[0x61, 0xD800, 0x62]);
        round_trip(&[0xDC00]);
        round_trip(&[0xD83D, 0xD83D, 0xDE00]);
        round_trip(&[0xDE00, 0xD83D]);
    }

    #[test]
    fn malformed_input_does_not_panic() {
        let mut out = Vec::new();
        push_utf16(&mut out, &[0xF0, 0x9F]);
        push_utf16(&mut out, &[0xE2]);
        push_utf16(&mut out, &[0xC3]);
    }
}
