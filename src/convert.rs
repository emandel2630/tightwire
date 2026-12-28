//! Copies between the host's per-channel Int32 buffers and interleaved hardware frames.
use crate::ks::Format;

/// # Safety
/// `src` must hold `n` frames of `f`; `dst` must hold `n` samples.
pub unsafe fn deinterleave(src: *const u8, f: &Format, ch: usize, dst: *mut i32, n: usize) {
    let (c, step) = (f.channels as usize, f.frame_bytes());
    match f.container {
        32 => { let s = (src as *const i32).add(ch); for i in 0..n { *dst.add(i) = *s.add(i * c); } }
        24 => { let s = src.add(ch * 3); for i in 0..n { let p = s.add(i * step); *dst.add(i) = i32::from_le_bytes([0, *p, *p.add(1), *p.add(2)]); } }
        _ => { let s = (src as *const i16).add(ch); for i in 0..n { *dst.add(i) = (*s.add(i * c) as i32) << 16; } }
    }
}
/// Narrower formats are rounded to nearest and saturate instead of wrapping.
/// # Safety
/// `src` must hold `n` samples; `dst` must hold `n` frames of `f`.
pub unsafe fn interleave(src: *const i32, dst: *mut u8, f: &Format, ch: usize, n: usize) {
    let (c, step) = (f.channels as usize, f.frame_bytes());
    match f.container {
        32 => { let d = (dst as *mut i32).add(ch); for i in 0..n { *d.add(i * c) = *src.add(i); } }
        24 => { let d = dst.add(ch * 3); for i in 0..n { let b = (*src.add(i)).saturating_add(1 << 7).to_le_bytes(); let p = d.add(i * step); *p = b[1]; *p.add(1) = b[2]; *p.add(2) = b[3]; } }
        _ => { let d = (dst as *mut i16).add(ch); for i in 0..n { *d.add(i * c) = ((*src.add(i)).saturating_add(1 << 15) >> 16) as i16; } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_every_container_and_channel() {
        for (container, mask) in [(32u16, !0i32), (24, !0xFF), (16, !0xFFFF)] {
            for channels in [1u16, 2, 6] {
                let f = Format { rate: 48000, channels, container, valid: container.min(24), float: false };
                let n = 37;
                let mut wire = vec![0u32; n * channels as usize + 1];
                let src: Vec<Vec<i32>> = (0..channels as i32).map(|c| (0..n as i32).map(|i| ((i - 18) * 50_000_017 + c * 7_000_003) & mask).collect()).collect();
                for (c, s) in src.iter().enumerate() { unsafe { interleave(s.as_ptr(), wire.as_mut_ptr() as _, &f, c, n) } }
                for (c, s) in src.iter().enumerate() {
                    let mut out = vec![0; n];
                    unsafe { deinterleave(wire.as_ptr() as _, &f, c, out.as_mut_ptr(), n) }
                    assert_eq!(&out, s, "{container} bit, {channels} ch, channel {c}");
                }
            }
        }
    }
    #[test]
    fn full_scale_saturates() {
        let f = Format { rate: 48000, channels: 1, container: 16, valid: 16, float: false };
        let (s, mut d) = ([i32::MAX, i32::MIN], [0i16; 2]);
        unsafe { interleave(s.as_ptr(), d.as_mut_ptr() as _, &f, 0, 2) }
        assert_eq!(d, [i16::MAX, i16::MIN]);
    }
}
