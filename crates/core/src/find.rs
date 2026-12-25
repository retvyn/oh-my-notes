use crate::editor::core::{Core, EditKind, TITLE};
use crate::model::*;
use regex::Regex;
use std::borrow::Cow;
use std::ops::Range;

pub const MAX_HITS: usize = 10_000;

const INLINE_NEEDLE_CAP: usize = 64;

pub fn compile(q: &str) -> Result<Option<Regex>, regex::Error> {
    if q.is_empty() {
        return Ok(None);
    }
    regex::RegexBuilder::new(q).case_insensitive(true).multi_line(true).size_limit(1 << 22).build().map(Some)
}

fn has_inline_objects(text: &RichText) -> bool {
    text.runs.iter().any(|r| r.marks.inline.is_some()) && text.text.contains('\u{fffc}')
}

pub fn find_re_into(text: &RichText, re: &Regex, limit: usize, out: &mut Vec<Range<usize>>) {
    if limit == 0 || text.text.is_empty() { return; }
    let raw: Vec<Range<usize>> = if has_inline_objects(text) {
        text.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r).collect()
    } else {
        vec![]
    };
    let mut taken = 0;
    for m in re.find_iter(&text.text) {
        let r = m.range();
        if r.is_empty() { continue; }
        if !raw.is_empty() && raw.iter().any(|o| o.start < r.end && r.start < o.end) { continue; }
        out.push(r);
        taken += 1;
        if taken >= limit { break; }
    }
}

fn fold_char(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

fn is_caseless(c: char) -> bool {
    matches!(
        c as u32,
        0x0000..=0x0040
            | 0x005B..=0x0060
            | 0x007B..=0x007F
            | 0x0588..=0x109F
            | 0x24EA..=0x2BFF
            | 0x2E00..=0xA63F
            | 0xAC00..=0xFF20
            | 0x1EA00..=0x10FFFF
    )
}

fn kmp_failure<T: Eq>(pat: &[T]) -> Vec<usize> {
    let mut fail = vec![0; pat.len()];
    let mut k = 0;
    for i in 1..pat.len() {
        while k > 0 && pat[i] != pat[k] { k = fail[k - 1]; }
        if pat[i] == pat[k] { k += 1; }
        fail[i] = k;
    }
    fail
}

fn byte_rarity(b: u8) -> u8 {
    match b {
        b' ' | b'e' | b't' | b'a' | b'o' | b'i' | b'n' | b's' | b'r' => 1,
        0xE4..=0xE9 => 2,
        b'h' | b'l' | b'd' | b'c' | b'u' | b'm' | b'p' | b'f' | b'g' => 3,
        0xE0..=0xEF | 0xC2..=0xC3 => 4,
        b'a'..=b'z' => 6,
        b'0'..=b'9' => 5,
        0x80..=0xBF => 8,
        _ => 7,
    }
}

fn pick_prefilter_pair(needle: &[u8]) -> (usize, usize) {
    let n = needle.len();
    if n <= 1 { return (0, 0); }
    let mut best0 = 0usize;
    let mut rank0 = byte_rarity(needle[0]);
    for (i, &b) in needle.iter().enumerate().skip(1) {
        let r = byte_rarity(b);
        if r > rank0 {
            best0 = i;
            rank0 = r;
        }
    }
    let mut best1 = if best0 == n - 1 { 0 } else { n - 1 };
    let mut rank1 = 0u8;
    for (i, &b) in needle.iter().enumerate() {
        if i == best0 { continue; }
        let r = byte_rarity(b) + if b != needle[best0] { 4 } else { 0 };
        if r > rank1 {
            best1 = i;
            rank1 = r;
        }
    }
    (best0, best1)
}

#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn swar_eq_mask(word: u64, splat: u64) -> u64 {
    let x = word ^ splat;
    x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
unsafe fn neon_movemask(eq: std::arch::aarch64::uint8x16_t) -> u64 {
    use std::arch::aarch64::*;
    unsafe {
        let narrow = vshrn_n_u16(vreinterpretq_u16_u8(eq), 4);
        vget_lane_u64(vreinterpret_u64_u8(narrow), 0)
    }
}

#[cfg(target_arch = "aarch64")]
fn contains_byte_pair(bytes: &[u8], b0: u8, b1: u8) -> bool {
    if bytes.len() < 2 { return false; }
    use std::arch::aarch64::*;
    let end = bytes.len() - 1;
    let ptr = bytes.as_ptr();
    let mut i = 0usize;
    unsafe {
        let v0 = vdupq_n_u8(b0);
        while i + 64 <= end {
            let e0 = vceqq_u8(vld1q_u8(ptr.add(i)), v0);
            let e1 = vceqq_u8(vld1q_u8(ptr.add(i + 16)), v0);
            let e2 = vceqq_u8(vld1q_u8(ptr.add(i + 32)), v0);
            let e3 = vceqq_u8(vld1q_u8(ptr.add(i + 48)), v0);
            let any = vorrq_u8(vorrq_u8(e0, e1), vorrq_u8(e2, e3));
            if vmaxvq_u8(any) != 0 {
                for (off, eq) in [(0usize, e0), (16, e1), (32, e2), (48, e3)] {
                    let mut m = neon_movemask(eq);
                    while m != 0 {
                        let lane = (m.trailing_zeros() >> 2) as usize;
                        if *ptr.add(i + off + lane + 1) == b1 { return true; }
                        m &= !(0xFu64 << (lane << 2));
                    }
                }
            }
            i += 64;
        }
        while i + 16 <= end {
            let eq = vceqq_u8(vld1q_u8(ptr.add(i)), v0);
            if vmaxvq_u8(eq) != 0 {
                let mut m = neon_movemask(eq);
                while m != 0 {
                    let lane = (m.trailing_zeros() >> 2) as usize;
                    if *ptr.add(i + lane + 1) == b1 { return true; }
                    m &= !(0xFu64 << (lane << 2));
                }
            }
            i += 16;
        }
    }
    while i < end {
        if bytes[i] == b0 && bytes[i + 1] == b1 { return true; }
        i += 1;
    }
    false
}

#[cfg(target_arch = "aarch64")]
fn contains_byte_triple(bytes: &[u8], b0: u8, b1: u8, b2: u8) -> bool {
    if bytes.len() < 3 { return false; }
    use std::arch::aarch64::*;
    let end = bytes.len() - 2;
    let ptr = bytes.as_ptr();
    let mut i = 0usize;
    unsafe {
        let v0 = vdupq_n_u8(b0);
        while i + 64 <= end {
            let e0 = vceqq_u8(vld1q_u8(ptr.add(i)), v0);
            let e1 = vceqq_u8(vld1q_u8(ptr.add(i + 16)), v0);
            let e2 = vceqq_u8(vld1q_u8(ptr.add(i + 32)), v0);
            let e3 = vceqq_u8(vld1q_u8(ptr.add(i + 48)), v0);
            let any = vorrq_u8(vorrq_u8(e0, e1), vorrq_u8(e2, e3));
            if vmaxvq_u8(any) != 0 {
                for (off, eq) in [(0usize, e0), (16, e1), (32, e2), (48, e3)] {
                    let mut m = neon_movemask(eq);
                    while m != 0 {
                        let lane = (m.trailing_zeros() >> 2) as usize;
                        let k = i + off + lane;
                        if *ptr.add(k + 1) == b1 && *ptr.add(k + 2) == b2 { return true; }
                        m &= !(0xFu64 << (lane << 2));
                    }
                }
            }
            i += 64;
        }
        while i + 16 <= end {
            let eq = vceqq_u8(vld1q_u8(ptr.add(i)), v0);
            if vmaxvq_u8(eq) != 0 {
                let mut m = neon_movemask(eq);
                while m != 0 {
                    let lane = (m.trailing_zeros() >> 2) as usize;
                    let k = i + lane;
                    if *ptr.add(k + 1) == b1 && *ptr.add(k + 2) == b2 { return true; }
                    m &= !(0xFu64 << (lane << 2));
                }
            }
            i += 16;
        }
    }
    while i < end {
        if bytes[i] == b0 && bytes[i + 1] == b1 && bytes[i + 2] == b2 { return true; }
        i += 1;
    }
    false
}

#[cfg(not(target_arch = "aarch64"))]
fn contains_byte_pair(bytes: &[u8], b0: u8, b1: u8) -> bool {
    if bytes.len() < 2 { return false; }
    let mut i = 0usize;
    let end = bytes.len() - 1;
    let s0 = u64::from_ne_bytes([b0; 8]);
    while i + 8 <= end {
        let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
        let mut m = swar_eq_mask(w, s0);
        while m != 0 {
            let lane = (m.trailing_zeros() / 8) as usize;
            if bytes[i + lane + 1] == b1 { return true; }
            m &= m - 1;
        }
        i += 8;
    }
    while i < end {
        if bytes[i] == b0 && bytes[i + 1] == b1 { return true; }
        i += 1;
    }
    false
}

#[cfg(not(target_arch = "aarch64"))]
fn contains_byte_triple(bytes: &[u8], b0: u8, b1: u8, b2: u8) -> bool {
    if bytes.len() < 3 { return false; }
    let mut i = 0usize;
    let end = bytes.len() - 2;
    let s0 = u64::from_ne_bytes([b0; 8]);
    while i + 8 <= end {
        let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
        let mut m = swar_eq_mask(w, s0);
        while m != 0 {
            let lane = (m.trailing_zeros() / 8) as usize;
            if bytes[i + lane + 1] == b1 && bytes[i + lane + 2] == b2 { return true; }
            m &= m - 1;
        }
        i += 8;
    }
    while i < end {
        if bytes[i] == b0 && bytes[i + 1] == b1 && bytes[i + 2] == b2 { return true; }
        i += 1;
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ByteMode {
    None,
    Exact,
    AsciiFold,
}

enum NeedleBuf {
    Inline { buf: [u8; INLINE_NEEDLE_CAP], len: u8 },
    Heap(Vec<u8>),
}

impl NeedleBuf {
    fn empty() -> Self {
        Self::Inline { buf: [0; INLINE_NEEDLE_CAP], len: 0 }
    }

    fn from_bytes(bytes: &[u8]) -> Self {
        if bytes.len() <= INLINE_NEEDLE_CAP {
            let mut buf = [0u8; INLINE_NEEDLE_CAP];
            buf[..bytes.len()].copy_from_slice(bytes);
            Self::Inline { buf, len: bytes.len() as u8 }
        } else {
            Self::Heap(bytes.to_vec())
        }
    }

    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { buf, len } => &buf[..*len as usize],
            Self::Heap(v) => v.as_slice(),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Inline { len, .. } => *len == 0,
            Self::Heap(v) => v.is_empty(),
        }
    }
}

pub struct PlainMatcher {
    mode: ByteMode,
    needle: NeedleBuf,
    p0: usize,
    p1: usize,
    mask0: u8,
    mask1: u8,
    has_i: bool,
    has_k: bool,
    pat: Vec<char>,
    fail: Vec<usize>,
    starts: Vec<usize>,
    raw_scratch: Vec<Range<usize>>,
}

impl PlainMatcher {
    pub fn new(q: &str) -> Self {
        if q.is_empty() {
            return Self {
                mode: ByteMode::None,
                needle: NeedleBuf::empty(),
                p0: 0,
                p1: 0,
                mask0: 0,
                mask1: 0,
                has_i: false,
                has_k: false,
                pat: vec![],
                fail: vec![],
                starts: vec![],
                raw_scratch: vec![],
            };
        }
        let mut all_caseless = true;
        let mut all_byte_fast = true;
        for c in q.chars() {
            if !is_caseless(c) {
                all_caseless = false;
                if !c.is_ascii() {
                    all_byte_fast = false;
                    break;
                }
            }
        }
        if all_caseless {
            let needle = NeedleBuf::from_bytes(q.as_bytes());
            let ns = needle.as_slice();
            let (p0, p1) = pick_prefilter_pair(ns);
            return Self {
                mode: ByteMode::Exact,
                needle,
                p0,
                p1,
                mask0: 0,
                mask1: 0,
                has_i: false,
                has_k: false,
                pat: vec![],
                fail: vec![],
                starts: vec![],
                raw_scratch: vec![],
            };
        }
        if all_byte_fast {
            let mut has_i = false;
            let mut has_k = false;
            let needle = if q.len() <= INLINE_NEEDLE_CAP {
                let mut buf = [0u8; INLINE_NEEDLE_CAP];
                for (dst, &b) in buf.iter_mut().zip(q.as_bytes()) {
                    let lb = b.to_ascii_lowercase();
                    has_i |= lb == b'i';
                    has_k |= lb == b'k';
                    *dst = lb;
                }
                NeedleBuf::Inline { buf, len: q.len() as u8 }
            } else {
                let v: Vec<u8> = q.bytes().map(|b| {
                    let lb = b.to_ascii_lowercase();
                    has_i |= lb == b'i';
                    has_k |= lb == b'k';
                    lb
                }).collect();
                NeedleBuf::Heap(v)
            };
            let ns = needle.as_slice();
            let (p0, p1) = pick_prefilter_pair(ns);
            let mask0 = if ns[p0].is_ascii_lowercase() { 0x20 } else { 0 };
            let mask1 = if ns[p1].is_ascii_lowercase() { 0x20 } else { 0 };
            return Self {
                mode: ByteMode::AsciiFold,
                needle,
                p0,
                p1,
                mask0,
                mask1,
                has_i,
                has_k,
                pat: vec![],
                fail: vec![],
                starts: vec![],
                raw_scratch: vec![],
            };
        }
        let pat: Vec<char> = q.chars().map(fold_char).collect();
        let fail = kmp_failure(&pat);
        let starts = vec![0; pat.len()];
        Self {
            mode: ByteMode::None,
            needle: NeedleBuf::empty(),
            p0: 0,
            p1: 0,
            mask0: 0,
            mask1: 0,
            has_i: false,
            has_k: false,
            pat,
            fail,
            starts,
            raw_scratch: vec![],
        }
    }

    pub fn is_empty(&self) -> bool { self.pat.is_empty() && self.needle.is_empty() }

    #[inline(always)]
    fn verify_and_push(
        &mut self,
        rich: Option<&RichText>,
        bytes: &[u8],
        start: usize,
        exact: bool,
        raw_checked: &mut bool,
        taken: &mut usize,
        out: Option<&mut Vec<Range<usize>>>,
    ) -> Option<usize> {
        let needle = self.needle.as_slice();
        let nlen = needle.len();
        let end = start + nlen;
        let matched = if nlen <= 2 {
            true
        } else if exact {
            &bytes[start..end] == needle
        } else {
            bytes[start..end].eq_ignore_ascii_case(needle)
        };
        if !matched { return None; }
        if let Some(text) = rich {
            if !*raw_checked {
                *raw_checked = true;
                self.raw_scratch.clear();
                if has_inline_objects(text) {
                    self.raw_scratch.extend(text.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r));
                }
            }
            if !self.raw_scratch.is_empty() && self.raw_scratch.iter().any(|r| r.start < end && start < r.end) {
                return None;
            }
        }
        if let Some(dst) = out {
            dst.push(start..end);
        }
        *taken += 1;
        Some(end)
    }

    #[cfg(target_arch = "aarch64")]
    fn find_bytes_neon<const EXACT: bool, const FOLD0: bool, const FOLD1: bool>(
        &mut self,
        bytes: &[u8],
        rich: Option<&RichText>,
        limit: usize,
        mut out: Option<&mut Vec<Range<usize>>>,
    ) -> bool {
        use std::arch::aarch64::*;
        let nlen = self.needle.as_slice().len();
        if bytes.len() < nlen { return false; }
        let last_start = bytes.len() - nlen + 1;
        let p0 = self.p0;
        let p1 = self.p1;
        let b0 = self.needle.as_slice()[p0];
        let b1 = self.needle.as_slice()[p1];
        let m0 = self.mask0;
        let m1 = self.mask1;
        let ptr = bytes.as_ptr();
        let mut taken = 0usize;
        let mut pos = 0usize;
        let mut next_min = 0usize;
        let mut raw_checked = false;

        unsafe {
            let vb0 = vdupq_n_u8(b0);
            let vb1 = vdupq_n_u8(b1);
            let vm0 = vdupq_n_u8(m0);
            let vm1 = vdupq_n_u8(m1);

            macro_rules! cmp16 {
                ($at:expr) => {{
                    let mut v0 = vld1q_u8(ptr.add($at + p0));
                    if FOLD0 { v0 = vorrq_u8(v0, vm0); }
                    let eq0 = vceqq_u8(v0, vb0);
                    if nlen > 1 {
                        let mut v1 = vld1q_u8(ptr.add($at + p1));
                        if FOLD1 { v1 = vorrq_u8(v1, vm1); }
                        vandq_u8(eq0, vceqq_u8(v1, vb1))
                    } else {
                        eq0
                    }
                }};
            }

            macro_rules! drain_mask {
                ($base:expr, $mask:expr) => {{
                    let mut m: u64 = $mask;
                    while m != 0 {
                        let lane = (m.trailing_zeros() >> 2) as usize;
                        m &= !(0xFu64 << (lane << 2));
                        let start = $base + lane;
                        if start < next_min { continue; }
                        if let Some(end) = self.verify_and_push(rich, bytes, start, EXACT, &mut raw_checked, &mut taken, out.as_deref_mut()) {
                            if taken >= limit { return true; }
                            next_min = end;
                            if next_min >= $base + 16 { break; }
                        }
                    }
                }};
            }

            while pos + 64 <= last_start {
                let e0 = cmp16!(pos);
                let e1 = cmp16!(pos + 16);
                let e2 = cmp16!(pos + 32);
                let e3 = cmp16!(pos + 48);
                let any = vorrq_u8(vorrq_u8(e0, e1), vorrq_u8(e2, e3));
                if vmaxvq_u8(any) != 0 {
                    let m0 = neon_movemask(e0);
                    if m0 != 0 { drain_mask!(pos, m0); }
                    let m1 = neon_movemask(e1);
                    if m1 != 0 && pos + 32 > next_min { drain_mask!(pos + 16, m1); }
                    let m2 = neon_movemask(e2);
                    if m2 != 0 && pos + 48 > next_min { drain_mask!(pos + 32, m2); }
                    let m3 = neon_movemask(e3);
                    if m3 != 0 && pos + 64 > next_min { drain_mask!(pos + 48, m3); }
                    if next_min > pos + 64 {
                        pos = next_min;
                        continue;
                    }
                }
                pos += 64;
            }
            while pos + 16 <= last_start {
                let e0 = cmp16!(pos);
                let m0 = neon_movemask(e0);
                if m0 != 0 {
                    drain_mask!(pos, m0);
                    if next_min > pos + 16 {
                        pos = next_min;
                        continue;
                    }
                }
                pos += 16;
            }
            if pos < last_start && last_start >= 16 {
                let tail_base = last_start - 16;
                if next_min < pos { next_min = pos; }
                let e0 = cmp16!(tail_base);
                let m0 = neon_movemask(e0);
                if m0 != 0 {
                    drain_mask!(tail_base, m0);
                }
                return taken > 0;
            }
        }
        if pos < next_min { pos = next_min; }
        while pos < last_start {
            if (bytes[pos + p0] | m0) == b0
                && (nlen == 1 || (bytes[pos + p1] | m1) == b1)
                && let Some(end) = self.verify_and_push(rich, bytes, pos, EXACT, &mut raw_checked, &mut taken, out.as_deref_mut())
            {
                if taken >= limit { return true; }
                pos = end;
                continue;
            }
            pos += 1;
        }
        taken > 0
    }

    #[cfg(target_arch = "x86_64")]
    fn find_bytes_sse2<const EXACT: bool, const FOLD0: bool, const FOLD1: bool>(
        &mut self,
        bytes: &[u8],
        rich: Option<&RichText>,
        limit: usize,
        mut out: Option<&mut Vec<Range<usize>>>,
    ) -> bool {
        use std::arch::x86_64::*;
        let nlen = self.needle.as_slice().len();
        if bytes.len() < nlen { return false; }
        let last_start = bytes.len() - nlen + 1;
        let p0 = self.p0;
        let p1 = self.p1;
        let b0 = self.needle.as_slice()[p0];
        let b1 = self.needle.as_slice()[p1];
        let m0 = self.mask0;
        let m1 = self.mask1;
        let ptr = bytes.as_ptr();
        let mut taken = 0usize;
        let mut pos = 0usize;
        let mut next_min = 0usize;
        let mut raw_checked = false;

        unsafe {
            let vb0 = _mm_set1_epi8(b0 as i8);
            let vb1 = _mm_set1_epi8(b1 as i8);
            let vm0 = _mm_set1_epi8(m0 as i8);
            let vm1 = _mm_set1_epi8(m1 as i8);
            while pos + 16 <= last_start {
                let mut v0 = _mm_loadu_si128(ptr.add(pos + p0) as *const __m128i);
                if FOLD0 { v0 = _mm_or_si128(v0, vm0); }
                let mut eq = _mm_cmpeq_epi8(v0, vb0);
                if nlen > 1 {
                    let mut v1 = _mm_loadu_si128(ptr.add(pos + p1) as *const __m128i);
                    if FOLD1 { v1 = _mm_or_si128(v1, vm1); }
                    eq = _mm_and_si128(eq, _mm_cmpeq_epi8(v1, vb1));
                }
                let mut mask = _mm_movemask_epi8(eq) as u32;
                if mask != 0 {
                    while mask != 0 {
                        let lane = mask.trailing_zeros() as usize;
                        mask &= mask - 1;
                        let start = pos + lane;
                        if start < next_min { continue; }
                        if let Some(end) = self.verify_and_push(rich, bytes, start, EXACT, &mut raw_checked, &mut taken, out.as_deref_mut()) {
                            if taken >= limit { return true; }
                            next_min = end;
                            if next_min >= pos + 16 { break; }
                        }
                    }
                    if next_min > pos + 16 {
                        pos = next_min;
                        continue;
                    }
                }
                pos += 16;
            }
        }
        if pos < next_min { pos = next_min; }
        while pos < last_start {
            if (bytes[pos + p0] | m0) == b0
                && (nlen == 1 || (bytes[pos + p1] | m1) == b1)
                && let Some(end) = self.verify_and_push(rich, bytes, pos, EXACT, &mut raw_checked, &mut taken, out.as_deref_mut())
            {
                if taken >= limit { return true; }
                pos = end;
                continue;
            }
            pos += 1;
        }
        taken > 0
    }

    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    fn find_bytes_swar(
        &mut self,
        bytes: &[u8],
        rich: Option<&RichText>,
        limit: usize,
        exact: bool,
        mut out: Option<&mut Vec<Range<usize>>>,
    ) -> bool {
        let nlen = self.needle.as_slice().len();
        if bytes.len() < nlen { return false; }
        let last_start = bytes.len() - nlen + 1;
        let p0 = self.p0;
        let p1 = self.p1;
        let b0 = self.needle.as_slice()[p0];
        let b1 = self.needle.as_slice()[p1];
        let m0 = self.mask0;
        let m1 = self.mask1;
        let splat0 = u64::from_ne_bytes([b0; 8]);
        let splat1 = u64::from_ne_bytes([b1; 8]);
        let sm0 = u64::from_ne_bytes([m0; 8]);
        let sm1 = u64::from_ne_bytes([m1; 8]);
        let mut taken = 0usize;
        let mut pos = 0usize;
        let mut next_min = 0usize;
        let mut raw_checked = false;

        while pos + 8 <= last_start {
            let w0 = u64::from_ne_bytes(bytes[pos + p0..pos + p0 + 8].try_into().unwrap()) | sm0;
            let mut hit = swar_eq_mask(w0, splat0);
            if nlen > 1 && hit != 0 {
                let w1 = u64::from_ne_bytes(bytes[pos + p1..pos + p1 + 8].try_into().unwrap()) | sm1;
                hit &= swar_eq_mask(w1, splat1);
            }
            if hit != 0 {
                while hit != 0 {
                    let lane = (hit.trailing_zeros() / 8) as usize;
                    hit &= hit - 1;
                    let start = pos + lane;
                    if start < next_min { continue; }
                    if let Some(end) = self.verify_and_push(rich, bytes, start, exact, &mut raw_checked, &mut taken, out.as_deref_mut()) {
                        if taken >= limit { return true; }
                        next_min = end;
                        if next_min >= pos + 8 { break; }
                    }
                }
                if next_min > pos + 8 {
                    pos = next_min;
                    continue;
                }
            }
            pos += 8;
        }
        if pos < next_min { pos = next_min; }
        while pos < last_start {
            if (bytes[pos + p0] | m0) == b0
                && (nlen == 1 || (bytes[pos + p1] | m1) == b1)
                && let Some(end) = self.verify_and_push(rich, bytes, pos, exact, &mut raw_checked, &mut taken, out.as_deref_mut())
            {
                if taken >= limit { return true; }
                pos = end;
                continue;
            }
            pos += 1;
        }
        taken > 0
    }

    fn find_bytes_fast(
        &mut self,
        bytes: &[u8],
        rich: Option<&RichText>,
        limit: usize,
        exact: bool,
        out: Option<&mut Vec<Range<usize>>>,
    ) -> bool {
        #[cfg(target_arch = "aarch64")]
        {
            match (exact, self.mask0 != 0, self.mask1 != 0) {
                (true, _, _) => self.find_bytes_neon::<true, false, false>(bytes, rich, limit, out),
                (false, true, true) => self.find_bytes_neon::<false, true, true>(bytes, rich, limit, out),
                (false, true, false) => self.find_bytes_neon::<false, true, false>(bytes, rich, limit, out),
                (false, false, true) => self.find_bytes_neon::<false, false, true>(bytes, rich, limit, out),
                (false, false, false) => self.find_bytes_neon::<false, false, false>(bytes, rich, limit, out),
            }
        }
        #[cfg(target_arch = "x86_64")]
        {
            match (exact, self.mask0 != 0, self.mask1 != 0) {
                (true, _, _) => self.find_bytes_sse2::<true, false, false>(bytes, rich, limit, out),
                (false, true, true) => self.find_bytes_sse2::<false, true, true>(bytes, rich, limit, out),
                (false, true, false) => self.find_bytes_sse2::<false, true, false>(bytes, rich, limit, out),
                (false, false, true) => self.find_bytes_sse2::<false, false, true>(bytes, rich, limit, out),
                (false, false, false) => self.find_bytes_sse2::<false, false, false>(bytes, rich, limit, out),
            }
        }
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        {
            self.find_bytes_swar(bytes, rich, limit, exact, out)
        }
    }

    fn find_core(&mut self, text: &str, rich: Option<&RichText>, limit: usize, mut out: Option<&mut Vec<Range<usize>>>) -> bool {
        if self.is_empty() || limit == 0 || text.is_empty() { return false; }
        let bytes = text.as_bytes();
        match self.mode {
            ByteMode::Exact => {
                if bytes.len() < self.needle.as_slice().len() { return false; }
                return self.find_bytes_fast(bytes, rich, limit, true, out);
            }
            ByteMode::AsciiFold => {
                if bytes.len() < self.needle.as_slice().len() { return false; }
                let ik_conflict = (self.has_i || self.has_k)
                    && !bytes.is_ascii()
                    && ((self.has_i && contains_byte_pair(bytes, 0xC4, 0xB0))
                        || (self.has_k && contains_byte_triple(bytes, 0xE2, 0x84, 0xAA)));
                if !ik_conflict {
                    return self.find_bytes_fast(bytes, rich, limit, false, out);
                }
            }
            ByteMode::None => {}
        }
        self.raw_scratch.clear();
        if let Some(rt) = rich && has_inline_objects(rt) {
            self.raw_scratch.extend(rt.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r));
        }
        if self.pat.is_empty() {
            let s = std::str::from_utf8(self.needle.as_slice()).unwrap_or("");
            self.pat.extend(s.chars().map(fold_char));
            self.fail = kmp_failure(&self.pat);
            self.starts.resize(self.pat.len(), 0);
        }
        let plen = self.pat.len();
        let mut matched = 0usize;
        let mut taken = 0usize;
        let mut ring = 0usize;
        for (byte_pos, c) in text.char_indices() {
            self.starts[ring] = byte_pos;
            let fc = fold_char(c);
            while matched > 0 && fc != self.pat[matched] { matched = self.fail[matched - 1]; }
            if fc == self.pat[matched] {
                matched += 1;
                if matched == plen {
                    let start_slot = if ring + 1 >= plen { ring + 1 - plen } else { ring + 1 };
                    let start = self.starts[start_slot];
                    let end = byte_pos + c.len_utf8();
                    if self.raw_scratch.is_empty() || !self.raw_scratch.iter().any(|r| r.start < end && start < r.end) {
                        if let Some(dst) = out.as_mut() {
                            dst.push(start..end);
                        }
                        taken += 1;
                        if taken >= limit { return true; }
                        matched = 0;
                    } else {
                        matched = self.fail[matched - 1];
                    }
                }
            }
            ring += 1;
            if ring == plen { ring = 0; }
        }
        taken > 0
    }

    pub fn find_into(&mut self, text: &RichText, limit: usize, out: &mut Vec<Range<usize>>) {
        self.find_core(&text.text, Some(text), limit, Some(out));
    }

    pub fn find_str_into(&mut self, text: &str, limit: usize, out: &mut Vec<Range<usize>>) {
        self.find_core(text, None, limit, Some(out));
    }

    pub fn contains_str(&mut self, text: &str) -> bool {
        self.find_core(text, None, 1, None)
    }
}

pub fn expand_all(text: &str, re: &Regex, hits: &[Range<usize>], with: &str) -> Vec<String> {
    let mut caps = re.captures_iter(text).peekable();
    hits.iter()
        .map(|r| {
            while caps.peek().is_some_and(|c| c.get(0).is_some_and(|m| m.start() < r.start)) {
                caps.next();
            }
            let mut out = String::new();
            match caps.peek() {
                Some(c) if c.get(0).map(|m| m.range()) == Some(r.clone()) => c.expand(with, &mut out),
                _ => out.push_str(with),
            }
            out
        })
        .collect()
}

pub fn replace_in(t: &mut RichText, r: Range<usize>, with: &str, plain: bool) {
    let marks = if plain {
        Marks::default()
    } else {
        let mut m = t.spans()
            .find(|(sr, _)| sr.start < r.end && sr.end > r.start)
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
        m.inline = None;
        m
    };
    t.replace_plain(r, with, marks);
}

pub fn find_in(text: &RichText, q: &str) -> Vec<Range<usize>> {
    let mut m = PlainMatcher::new(q);
    let mut out = vec![];
    m.find_into(text, usize::MAX, &mut out);
    out
}

pub fn replace_all(core: &mut Core, q: &str, with: &str, regex: bool) -> Result<usize, regex::Error> {
    let re = if regex { compile(q)? } else { None };
    if q.is_empty() { return Ok(0); }
    let mut matcher = (!regex).then(|| PlainMatcher::new(q));
    let mut edits: Vec<(BlockId, Range<usize>, Cow<'_, str>)> = vec![];
    let mut hits = vec![];
    core.for_each_visible_text_block(|_, id, t| {
        if edits.len() > MAX_HITS { return false; }
        hits.clear();
        let rem = MAX_HITS + 1 - edits.len();
        match (&re, &mut matcher) {
            (Some(re), _) => find_re_into(t, re, rem, &mut hits),
            (None, Some(m)) => m.find_into(t, rem, &mut hits),
            _ => {}
        }
        if !hits.is_empty() {
            match &re {
                Some(re) => {
                    let texts = expand_all(&t.text, re, &hits, with);
                    edits.extend(hits.iter().cloned().zip(texts).map(|(r, s)| (id, r, Cow::Owned(s))));
                }
                None => {
                    edits.extend(hits.iter().cloned().map(|r| (id, r, Cow::Borrowed(with))));
                }
            }
        }
        edits.len() <= MAX_HITS
    });
    edits.truncate(MAX_HITS);
    if edits.is_empty() { return Ok(0); }
    core.checkpoint(EditKind::Other);
    let n = edits.len();
    for (id, r, s) in edits.into_iter().rev() {
        if let Some(t) = core.text_mut(id) { replace_in(t, r, &s, id == TITLE); }
    }
    core.fix_selection();
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{InlineKind, Marks};

    #[test]
    fn plain_matcher_handles_ascii_cjk_unicode_and_inline_objects() {
        let mut rt = RichText::default();
        rt.push("AbC abc aBc ", Marks::default());
        let mut im = Marks::default();
        im.inline = Some(crate::docxml::to_inline(InlineKind::Equation("abc".into())));
        rt.push("\u{fffc}", im);
        rt.push(" 产品知识 ABC 产品知识库", Marks::default());

        let mut m = PlainMatcher::new("abc");
        let mut hits = vec![];
        m.find_into(&rt, 100, &mut hits);
        let found: Vec<&str> = hits.iter().map(|r| &rt.text[r.clone()]).collect();
        assert_eq!(found, vec!["AbC", "abc", "aBc", "ABC"]);

        let mut limited = vec![];
        m.find_into(&rt, 2, &mut limited);
        assert_eq!(limited.len(), 2);

        let mut m_cjk = PlainMatcher::new("产品知识");
        let mut cjk_hits = vec![];
        m_cjk.find_into(&rt, 100, &mut cjk_hits);
        let cjk_found: Vec<&str> = cjk_hits.iter().map(|r| &rt.text[r.clone()]).collect();
        assert_eq!(cjk_found, vec!["产品知识", "产品知识"]);

        let rep = RichText::plain("aaaa");
        let mut m_rep = PlainMatcher::new("aa");
        let mut rep_hits = vec![];
        m_rep.find_into(&rep, 100, &mut rep_hits);
        assert_eq!(rep_hits, vec![0..2, 2..4]);

        let uni = RichText::plain("Über Ωmega über 中文TEXT段落 İstanbul Kelvin");
        let mut m_uni = PlainMatcher::new("über");
        let mut uni_hits = vec![];
        m_uni.find_into(&uni, 100, &mut uni_hits);
        let uni_found: Vec<&str> = uni_hits.iter().map(|r| &uni.text[r.clone()]).collect();
        assert_eq!(uni_found, vec!["Über", "über"]);
        assert_eq!(find_in(&uni, "text").iter().map(|r| &uni.text[r.clone()]).collect::<Vec<_>>(), vec!["TEXT"]);
        assert_eq!(find_in(&uni, "istanbul").iter().map(|r| &uni.text[r.clone()]).collect::<Vec<_>>(), vec!["İstanbul"]);
        assert_eq!(find_in(&uni, "kelvin").iter().map(|r| &uni.text[r.clone()]).collect::<Vec<_>>(), vec!["Kelvin"]);
        for c in '\0'..=char::MAX {
            let fc = fold_char(c);
            if c >= '\u{80}' && fc.is_ascii() {
                assert!(matches!(c, '\u{0130}' | '\u{212A}'), "unexpected char folding to ASCII: U+{:04X}", c as u32);
            }
            if is_caseless(fc) {
                assert_eq!(c, fc, "non-unique preimage for caseless U+{:04X} from U+{:04X}", fc as u32, c as u32);
            }
        }
    }

    fn naive_find(text: &RichText, q: &str, limit: usize) -> Vec<Range<usize>> {
        let pat: Vec<char> = q.chars().map(fold_char).collect();
        if pat.is_empty() || limit == 0 || text.text.is_empty() {
            return vec![];
        }
        let raw: Vec<Range<usize>> = text.spans().filter(|(_, m)| m.inline.is_some()).map(|(r, _)| r).collect();
        let chars: Vec<(usize, char)> = text.text.char_indices().map(|(i, c)| (i, fold_char(c))).collect();
        let mut out = vec![];
        let mut i = 0usize;
        while i + pat.len() <= chars.len() {
            if (0..pat.len()).all(|k| chars[i + k].1 == pat[k]) {
                let start = chars[i].0;
                let end = chars.get(i + pat.len()).map_or(text.text.len(), |(o, _)| *o);
                if !raw.iter().any(|r| r.start < end && start < r.end) {
                    out.push(start..end);
                    if out.len() >= limit {
                        break;
                    }
                    i += pat.len();
                    continue;
                }
            }
            i += 1;
        }
        out
    }

    #[test]
    fn plain_matcher_differential_property_matches_naive_oracle() {
        let mut im = Marks::default();
        im.inline = Some(crate::docxml::to_inline(InlineKind::Equation("x".into())));

        let edge_cases: &[(&str, &str, &[usize])] = &[
            ("aabaaab ababababab aab", "abab", &[0, 1, 2, 10]),
            ("aabaaab aabaab", "aab", &[1, 2, 10]),
            ("aaaaa", "a", &[0, 1, 2, 10]),
            ("中中中中中产中产中", "中中", &[0, 1, 2, 10]),
            ("中产中产中中产中产", "中产中", &[1, 2, 10]),
            ("Über ÜBER über", "über", &[1, 2, 10]),
            ("İstanbul istanbul Kelvin kelvin", "istanbul", &[1, 2, 10]),
            ("İstanbul istanbul Kelvin kelvin", "kelvin", &[1, 2, 10]),
            ("a\u{fffc}aba\u{fffc}ab abab", "ab", &[1, 2, 10]),
        ];
        for &(hay, q, limits) in edge_cases {
            let mut rt = RichText::default();
            for part in hay.split('\u{fffc}') {
                if !rt.is_empty() {
                    rt.push("\u{fffc}", im.clone());
                }
                rt.push(part, Marks::default());
            }
            for &lim in limits {
                let mut m = PlainMatcher::new(q);
                let mut got = vec![];
                m.find_into(&rt, lim, &mut got);
                assert_eq!(got, naive_find(&rt, q, lim), "hay={hay:?} q={q:?} lim={lim}");
            }
        }

        let mut rt_overlap = RichText::default();
        rt_overlap.push("a", Marks::default());
        rt_overlap.push("\u{fffc}", im.clone());
        rt_overlap.push("a\u{fffc}a", Marks::default());
        for &q in &["a\u{fffc}a", "\u{fffc}a", "a\u{fffc}"] {
            let mut m = PlainMatcher::new(q);
            let mut got = vec![];
            m.find_into(&rt_overlap, 10, &mut got);
            assert_eq!(got, naive_find(&rt_overlap, q, 10), "overlap q={q:?}");
        }

        let alphabet = ["a", "A", "b", "B", "i", "I", "k", "K", "中", "产", "Ü", "ü", "İ", "K", "\u{fffc}"];
        let queries = [
            "", "a", "ab", "abab", "aab", "aa", "ik", "ki", "i", "k",
            "中", "中中", "中产中", "a中", "ü", "a\u{fffc}", "\u{fffc}a", "a\u{fffc}a",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..200 {
            let len = (next() as usize) % 160;
            let mut rt = RichText::default();
            for _ in 0..len {
                let tok = alphabet[(next() as usize) % alphabet.len()];
                if tok == "\u{fffc}" && (next() & 1) == 0 {
                    rt.push(tok, im.clone());
                } else {
                    rt.push(tok, Marks::default());
                }
            }
            for &q in &queries {
                let mut m = PlainMatcher::new(q);
                for &lim in &[0usize, 1, 2, 5, usize::MAX] {
                    let mut got = vec![];
                    m.find_into(&rt, lim, &mut got);
                    let want = naive_find(&rt, q, lim);
                    assert_eq!(got, want, "case={case} q={q:?} lim={lim} text={:?}", rt.text);
                }
            }
        }
    }

    #[test]
    fn plain_matcher_str_api_matches_rich_text_and_contains() {
        let samples = [
            "Hello Wiki Knowledge Base",
            "pure ascii knowledge and interface testing",
            "Über Ωmega über 中文TEXT段落 İstanbul Kelvin",
            "产品知识库 产品知识",
            "aaaa",
            "",
        ];
        let queries = ["", "wiki", "knowledge", "interface", "text", "über", "istanbul", "kelvin", "产品知识", "aa", "zzz"];
        for hay in samples {
            let rt = RichText::plain(hay);
            for q in queries {
                let mut m = PlainMatcher::new(q);
                let mut rich_hits = vec![];
                let mut str_hits = vec![];
                m.find_into(&rt, 100, &mut rich_hits);
                m.find_str_into(hay, 100, &mut str_hits);
                assert_eq!(str_hits, rich_hits, "hay={hay:?} q={q:?}");
                assert_eq!(m.contains_str(hay), !rich_hits.is_empty(), "contains hay={hay:?} q={q:?}");
                let mut lim1 = vec![];
                m.find_str_into(hay, 1, &mut lim1);
                assert_eq!(lim1.len(), usize::from(!rich_hits.is_empty()));
            }
        }
    }

    #[test]
    #[ignore]
    fn bench_core_hotpaths() {
        use crate::editor::core::{Core, Pos, Selection, path_index, word_at};
        use crate::{diff, docxml, markdown, spacing};
        use std::hint::black_box;
        use std::time::Instant;

        fn synthetic_doc(target_chars: usize) -> Document {
            let mut blocks = Vec::new();
            let mut chars = 0usize;
            let mut sec = 0usize;
            let para_a = "产品知识库系统在大型文档编辑与长文本排版场景下需要保持稳定帧率与极低内存分配。This paragraph mixes English text and 中文内容 to exercise both ASCII and Unicode paths in search, grapheme navigation, and RichText run coalescing.";
            let para_b = "在实际协作中，研发团队需要频繁在合订本中进行正文输入、退格删除、连续中文输入法候选切换以及全文查找高亮。Continuous typing, backspace, IME composition, and find matching must remain O(1) or O(visible) regardless of document length.";
            while chars < target_chars {
                sec += 1;
                let h_text = format!("第 {sec} 章：产品知识库与高性能编辑架构概览 Section {sec}");
                chars += h_text.chars().count();
                blocks.push(Block::new(BlockKind::Heading { level: if sec % 5 == 1 { 1 } else { 2 }, seq_auto: false }, RichText::plain(h_text)));
                for k in 0..12 {
                    if chars >= target_chars { break; }
                    let body = if k % 2 == 0 { format!("{para_a} [S{sec}-P{k}]") } else { format!("{para_b} [S{sec}-P{k}]") };
                    chars += body.chars().count();
                    let mut rt = RichText::default();
                    if k % 4 == 0 {
                        let mut split = body.len() / 2;
                        while !body.is_char_boundary(split) { split -= 1; }
                        rt.push(&body[..split], Marks::default());
                        rt.push(&body[split..], Marks { bold: true, ..Marks::default() });
                    } else {
                        rt = RichText::plain(body);
                    }
                    let kind = match k {
                        3 => BlockKind::Bullet,
                        7 => BlockKind::Ordered { seq: None },
                        11 => BlockKind::code("Rust"),
                        _ => BlockKind::Text,
                    };
                    let b = if matches!(kind, BlockKind::Code { .. }) {
                        let code = format!("fn section_{sec}(n: usize) -> usize {{\n    let text = \"product knowledge\";\n    n + text.len()\n}}");
                        Block::new(kind, RichText::plain(code))
                    } else {
                        Block::new(kind, rt)
                    };
                    blocks.push(b);
                }
            }
            Document { title: RichText::plain("产品知识库 · 合订本（100 万字合成基准）"), blocks, ..Default::default() }
        }

        fn bench<R>(name: &str, iters: usize, warmup: usize, mut f: impl FnMut() -> R) {
            for _ in 0..warmup { black_box(f()); }
            let mut us = Vec::with_capacity(iters);
            for _ in 0..iters {
                let t0 = Instant::now();
                black_box(f());
                us.push(t0.elapsed().as_secs_f64() * 1e6);
            }
            us.sort_by(f64::total_cmp);
            let p50 = us[us.len() / 2];
            let p95 = us[((us.len().saturating_sub(1) as f64) * 0.95).round() as usize];
            eprintln!("BENCH {:<28} p50={:10.2} us  p95={:10.2} us", name, p50, p95);
        }

        let doc = synthetic_doc(1_000_000);
        let core = Core::new(doc.clone());

        let mut hits = Vec::new();
        bench("find_ascii_text", 30, 3, || {
            let mut m = PlainMatcher::new("text");
            let mut n = 0usize;
            core.for_each_visible_text_block(|_, _, t| { hits.clear(); m.find_into(t, 10_000, &mut hits); n += hits.len(); true });
            n
        });
        bench("find_ascii_ik_knowledge", 30, 3, || {
            let mut m = PlainMatcher::new("knowledge");
            let mut n = 0usize;
            core.for_each_visible_text_block(|_, _, t| { hits.clear(); m.find_into(t, 10_000, &mut hits); n += hits.len(); true });
            n
        });
        bench("find_cjk_4char", 30, 3, || {
            let mut m = PlainMatcher::new("产品知识");
            let mut n = 0usize;
            core.for_each_visible_text_block(|_, _, t| { hits.clear(); m.find_into(t, 10_000, &mut hits); n += hits.len(); true });
            n
        });
        bench("find_mixed_cjk_ascii", 30, 3, || {
            let mut m = PlainMatcher::new("中文内容 to");
            let mut n = 0usize;
            core.for_each_visible_text_block(|_, _, t| { hits.clear(); m.find_into(t, 10_000, &mut hits); n += hits.len(); true });
            n
        });
        bench("find_replace_all_plain", 5, 1, || {
            let mut c = core.clone();
            replace_all(&mut c, "Section", "Part", false).unwrap()
        });

        let xml = docxml::serialize(&doc);
        bench("docxml_serialize_1m", 10, 2, || docxml::serialize(&doc).len());
        bench("docxml_parse_1m", 10, 2, || docxml::parse(&xml).unwrap().blocks.len());

        let md = markdown::export(&doc, &markdown::Options::default()).text;
        bench("markdown_export_1m", 5, 1, || markdown::export(&doc, &markdown::Options::default()).text.len());
        bench("markdown_parse_1m", 5, 1, || markdown::parse_file(&md, "t", None).blocks.len());

        let doc500 = synthetic_doc(90_000);
        let md500 = markdown::write_file(&doc500, "", None);
        let mut doc500_ed = markdown::parse_file(&md500, "t", None);
        for i in [5usize, 50, 120, 250, 400] {
            if let Some(b) = doc500_ed.blocks.get_mut(i) {
                b.text.insert_plain(0, "EDITED ", Marks::default());
            }
        }
        bench("markdown_preserve_500", 5, 1, || {
            markdown::write_file_with(&doc500_ed, "", &markdown::Options { original: Some(&md500), ..Default::default() }).text.len()
        });

        let old_1200: String = (0..1200).map(|i| format!("Line {i:04}: 产品知识库文档行内容 paragraph sample text {i}")).collect::<Vec<_>>().join("\n");
        let mut new_few: Vec<String> = old_1200.lines().map(str::to_string).collect();
        for i in [10, 300, 600, 900, 1150] { new_few[i] = format!("Modified line {i}"); }
        let new_few = new_few.join("\n");
        let mut new_many: Vec<String> = old_1200.lines().map(str::to_string).collect();
        for i in (0..1200).step_by(8) { new_many[i] = format!("Changed block {i}"); }
        let new_many = new_many.join("\n");
        bench("diff_1200_few_edits", 10, 2, || diff::diff(&old_1200, &new_few, true).len());
        bench("diff_1200_many_edits", 10, 2, || diff::diff(&old_1200, &new_many, true).len());

        let xml500_a = docxml::serialize(&doc500);
        let mut doc500_b = doc500.clone();
        if let Some(b) = doc500_b.blocks.get_mut(10) { b.text.insert_plain(0, "Changed ", Marks::default()); }
        let xml500_b = docxml::serialize(&doc500_b);
        bench("diff_xml_500", 5, 1, || diff::diff(&xml500_a, &xml500_b, false).len());

        bench("spacing_text_gaps_1m", 10, 2, || {
            let mut total = 0usize;
            doc.for_each_block(|b| total += spacing::text_gaps(&b.text).len());
            total
        });
        let dense_gap_text = RichText::plain("用iPhone拍了3张照片在MacBook上编辑Rust代码和Python脚本".repeat(10));
        let dense_gaps = spacing::text_gaps(&dense_gap_text);
        bench("spacing_insert_spaces", 50, 5, || {
            let mut rt = dense_gap_text.clone();
            spacing::insert_spaces(&mut rt, &dense_gaps);
            rt.len()
        });

        let cjk_sentence = "产品知识库系统在大型文档编辑与长文本排版场景下需要保持稳定帧率与极低内存分配";
        bench("editor_word_at_cjk_200", 10, 2, || {
            let mut sum = 0usize;
            for k in 0..200 {
                let off = (k * 3) % cjk_sentence.len();
                let off = cjk_sentence.floor_char_boundary(off);
                sum += word_at(cjk_sentence, off).len();
            }
            sum
        });

        let mut core_sel = core.clone();
        let u = core_sel.units();
        let mid_id = u[u.len() / 2].id;
        core_sel.sel = Selection { anchor: Pos::new(mid_id, 0), head: Pos::new(mid_id, 10) };
        bench("editor_mark_active_single", 50, 5, || core_sel.mark_active(|m| m.bold));
        let b1 = u[100].id;
        let b2 = u[120].id;
        core_sel.sel = Selection { anchor: Pos::new(b1, 0), head: Pos::new(b2, 5) };
        bench("editor_mark_active_20blk", 30, 3, || core_sel.mark_active(|m| m.bold));
        core_sel.sel = Selection { anchor: Pos::new(mid_id, 0), head: Pos::new(mid_id, 10) };
        bench("editor_toggle_mark_single", 10, 2, || { core_sel.toggle_mark(|m| m.bold, |m, v| m.bold = v); });

        bench("editor_units_1m", 30, 3, || core.units().len());
        bench("editor_path_index_1m", 20, 3, || path_index(&core.doc.blocks).len());
        bench("editor_insert_200_blocks", 10, 2, || {
            let mut c = core.clone();
            let batch: Vec<Block> = (0..200).map(|i| Block::text(&format!("inserted {i}"))).collect();
            c.sel = Selection::caret(Pos::new(u[10].id, 0));
            c.insert_blocks(batch)
        });
    }
}
