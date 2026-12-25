use anyhow::{Context as _, Result};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path};

pub const BIG: u64 = 0xFFFF_FFFF;
pub const MAX_ZIP_ENTRIES: usize = 200_000;
pub const MAX_CENTRAL_DIR_BYTES: u64 = 64 * 1024 * 1024;
const BUF_CAP: usize = 256 * 1024;
const STAGE_MAX: usize = 256 * 1024;

pub fn is_precompressed(name: &str) -> bool {
    let leaf = name.rsplit('/').next().unwrap_or(name);
    let Some((_, ext)) = leaf.rsplit_once('.') else { return false };
    if ext.len() > 5 || !ext.is_ascii() { return false }
    let mut low = [0u8; 5];
    for (dst, &b) in low.iter_mut().zip(ext.as_bytes()) { *dst = b.to_ascii_lowercase(); }
    matches!(
        std::str::from_utf8(&low[..ext.len()]).unwrap_or(""),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "avif" | "jxl" | "ico" | "pdf"
            | "zip" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "tbz2" | "7z" | "rar" | "zst" | "br" | "lz4"
            | "mp3" | "m4a" | "m4b" | "aac" | "ogg" | "opus" | "flac"
            | "mp4" | "mov" | "m4v" | "webm" | "mkv" | "avi" | "wmv" | "flv" | "3gp"
            | "docx" | "xlsx" | "pptx" | "epub" | "apk" | "ipa" | "jar" | "war" | "dmg" | "woff" | "woff2"
    )
}

pub fn dos_time(secs: u64) -> (u16, u16) {
    let secs = secs.max(315_532_800);
    let (y, mo, d, h, mi) = crate::time::civil(secs);
    let s = ((secs as i64 + crate::time::local_offset()).rem_euclid(60)) as u16;
    ((((h as u16) << 11) | ((mi as u16) << 5) | (s / 2)), (((y - 1980).clamp(0, 127) as u16) << 9) | ((mo as u16) << 5) | d as u16)
}

pub fn is_safe_leaf(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0']) && name != ".."
}

pub fn validate_safe_rel_path(raw: &str) -> Result<String> {
    anyhow::ensure!(!raw.is_empty(), "归档路径不能为空");
    anyhow::ensure!(!raw.contains('\0'), "归档路径包含非法空字节");
    anyhow::ensure!(!raw.starts_with('/') && !raw.starts_with('\\'), "归档包含绝对路径：{raw}");
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    anyhow::ensure!(!trimmed.is_empty(), "归档路径无效：{raw}");
    let mut parts = Vec::new();
    for (idx, seg) in trimmed.split('/').enumerate() {
        anyhow::ensure!(!seg.is_empty() && seg != "." && seg != "..", "归档包含不安全路径：{raw}");
        anyhow::ensure!(idx > 0 || seg.len() < 2 || seg.as_bytes()[1] != b':', "归档包含驱动器绝对路径：{raw}");
        parts.push(seg);
    }
    anyhow::ensure!(Path::new(trimmed).components().all(|c| matches!(c, Component::Normal(_))), "归档包含非法路径组件：{raw}");
    Ok(parts.join("/"))
}

#[cfg(not(target_family = "wasm"))]
pub fn replace_file(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    for wait in [5, 10, 20, 40, 80, 160, 320, 400] {
        match std::fs::rename(tmp, dest) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(std::time::Duration::from_millis(wait)),
            r => return r,
        }
    }
    std::fs::rename(tmp, dest)
}

#[cfg(not(target_family = "wasm"))]
fn write_via_temp<T>(dest: &Path, prefix: &str, suffix: &str, f: impl FnOnce(std::fs::File) -> Result<T>) -> Result<T> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_context(|| format!("创建目录失败：{}", parent.display()))?;
    }
    let tmp = dest.with_file_name(format!("{prefix}{}-{}{suffix}", std::process::id(), uuid::Uuid::new_v4()));
    let out = match std::fs::File::create(&tmp).with_context(|| format!("创建文件失败：{}", tmp.display())).and_then(f) {
        Ok(v) => v,
        Err(err) => { let _ = std::fs::remove_file(&tmp); return Err(err) }
    };
    if let Err(err) = replace_file(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err).with_context(|| format!("写入文件失败：{}", dest.display()));
    }
    Ok(out)
}

struct Buf(Vec<u8>);
impl Buf {
    fn with_capacity(n: usize) -> Self { Self(Vec::with_capacity(n)) }
    fn clear(&mut self) { self.0.clear(); }
    fn u16(&mut self, v: u16) { self.0.extend(v.to_le_bytes()); }
    fn u32(&mut self, v: u32) { self.0.extend(v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.0.extend(v.to_le_bytes()); }
    fn bytes(&mut self, b: &[u8]) { self.0.extend(b); }
}

struct Record { name: Vec<u8>, method: u16, crc: u32, size: u64, packed: u64, offset: u64, time: (u16, u16), dir: bool }
struct CountWriter<'a, W> { inner: &'a mut W, written: u64 }
impl<W: Write> Write for CountWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> { let n = self.inner.write(buf)?; self.written += n as u64; Ok(n) }
    fn flush(&mut self) -> std::io::Result<()> { self.inner.flush() }
}

pub struct ZipWriter<W: Write + Seek> {
    w: BufWriter<W>, pos: u64, records: Vec<Record>, buf: Vec<u8>, staging: Vec<u8>,
}

impl<W: Write + Seek> ZipWriter<W> {
    pub fn new(inner: W) -> Self {
        Self { w: BufWriter::with_capacity(BUF_CAP, inner), pos: 0, records: Vec::new(), buf: vec![0u8; BUF_CAP], staging: Vec::new() }
    }

    fn write_tracked(&mut self, data: &[u8]) -> Result<()> {
        self.w.write_all(data)?;
        self.pos += data.len() as u64;
        Ok(())
    }

    fn write_local_header(&mut self, r: &Record, zip64: bool) -> Result<()> {
        let mut h = Buf::with_capacity(30 + r.name.len() + if zip64 { 20 } else { 0 });
        h.u32(0x0403_4b50); h.u16(if zip64 { 45 } else { 20 }); h.u16(0x0800); h.u16(r.method);
        h.u16(r.time.0); h.u16(r.time.1); h.u32(r.crc);
        h.u32(if zip64 { u32::MAX } else { r.packed as u32 }); h.u32(if zip64 { u32::MAX } else { r.size as u32 });
        h.u16(r.name.len() as u16); h.u16(if zip64 { 20 } else { 0 }); h.bytes(&r.name);
        if zip64 { h.u16(1); h.u16(16); h.u64(r.size); h.u64(r.packed); }
        self.write_tracked(&h.0)
    }

    fn write_mem_entry(&mut self, name: &str, data: &[u8], modified: u64, allow_deflate: bool) -> Result<()> {
        let nb = name.as_bytes();
        anyhow::ensure!(nb.len() <= u16::MAX as usize, "归档路径过长：{name}");
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let size = data.len() as u64;
        let mut method = 0u16;
        let use_staging = if allow_deflate && !is_precompressed(name) && data.len() > 64 {
            self.staging.clear();
            let mut z = flate2::write::DeflateEncoder::new(&mut self.staging, flate2::Compression::fast());
            z.write_all(data)?;
            z.finish()?;
            if self.staging.len() < data.len() { method = 8; true } else { false }
        } else { false };
        let packed = if use_staging { self.staging.len() as u64 } else { size };
        let rec = Record { name: nb.to_vec(), method, crc: crc.sum(), size, packed, offset: self.pos, time: dos_time(modified), dir: false };
        self.write_local_header(&rec, size >= BIG || packed >= BIG)?;
        if use_staging { self.w.write_all(&self.staging)?; self.pos += packed; } else { self.write_tracked(data)?; }
        self.records.push(rec);
        Ok(())
    }

    pub fn add_dir(&mut self, name: &str, modified: u64) -> Result<()> {
        let nb = name.as_bytes();
        anyhow::ensure!(nb.len() <= u16::MAX as usize, "归档路径过长：{name}");
        let rec = Record { name: nb.to_vec(), method: 0, crc: 0, size: 0, packed: 0, offset: self.pos, time: dos_time(modified), dir: true };
        self.write_local_header(&rec, false)?;
        self.records.push(rec);
        Ok(())
    }

    pub fn add_bytes(&mut self, name: &str, data: &[u8], modified: u64) -> Result<()> { self.write_mem_entry(name, data, modified, true) }
    pub fn add_stored_bytes(&mut self, name: &str, data: &[u8], modified: u64) -> Result<()> { self.write_mem_entry(name, data, modified, false) }

    #[cfg(not(target_family = "wasm"))]
    pub fn add_file(&mut self, name: &str, path: &Path, size_hint: u64, modified: u64) -> Result<u64> {
        let nb = name.as_bytes();
        anyhow::ensure!(nb.len() <= u16::MAX as usize, "归档路径过长：{name}");
        let mut file = std::fs::File::open(path).with_context(|| format!("读取文件失败：{}", path.display()))?;
        if size_hint <= STAGE_MAX as u64 {
            let mut raw = std::mem::take(&mut self.buf);
            let (mut total, mut eof) = (0usize, false);
            while total < STAGE_MAX {
                match file.read(&mut raw[total..STAGE_MAX]) {
                    Ok(0) => { eof = true; break; }
                    Ok(n) => total += n,
                    Err(e) => { self.buf = raw; return Err(e.into()); }
                }
            }
            if eof {
                let res = self.write_mem_entry(name, &raw[..total], modified, true);
                self.buf = raw;
                res?;
                return Ok(total as u64);
            }
            self.buf = raw;
            file.seek(SeekFrom::Start(0))?;
        }
        let (deflate, zip64, offset) = (!is_precompressed(name) && size_hint > 64, size_hint >= BIG - (BIG >> 4), self.pos);
        let mut rec = Record { name: nb.to_vec(), method: if deflate { 8 } else { 0 }, crc: 0, size: 0, packed: 0, offset, time: dos_time(modified), dir: false };
        self.write_local_header(&rec, zip64)?;
        let (mut crc, mut written) = (flate2::Crc::new(), 0u64);
        let mut pump = |sink: &mut dyn Write| -> Result<()> {
            loop {
                let n = file.read(&mut self.buf)?;
                if n == 0 { return Ok(()) }
                crc.update(&self.buf[..n]);
                written += n as u64;
                sink.write_all(&self.buf[..n])?;
            }
        };
        let packed = if deflate {
            let mut cw = CountWriter { inner: &mut self.w, written: 0 };
            let mut z = flate2::write::DeflateEncoder::new(&mut cw, flate2::Compression::fast());
            pump(&mut z)?;
            z.finish()?;
            cw.written
        } else {
            pump(&mut self.w)?;
            written
        };
        self.pos += packed;
        (rec.crc, rec.size, rec.packed) = (crc.sum(), written, packed);
        anyhow::ensure!(zip64 || (rec.size < BIG && rec.packed < BIG), "文件 {name} 在打包过程中超过 4 GB 限制");
        self.w.seek(SeekFrom::Start(offset + 14))?;
        self.w.write_all(&rec.crc.to_le_bytes())?;
        if zip64 {
            self.w.seek(SeekFrom::Start(offset + 30 + rec.name.len() as u64 + 4))?;
            self.w.write_all(&rec.size.to_le_bytes())?;
            self.w.write_all(&rec.packed.to_le_bytes())?;
        } else {
            self.w.write_all(&(rec.packed as u32).to_le_bytes())?;
            self.w.write_all(&(rec.size as u32).to_le_bytes())?;
        }
        self.w.seek(SeekFrom::Start(self.pos))?;
        self.records.push(rec);
        Ok(written)
    }

    pub fn finish(mut self) -> Result<(W, u64)> {
        let start = self.pos;
        let (mut h, mut extra) = (Buf::with_capacity(128), Buf::with_capacity(24));
        for r in &self.records {
            extra.clear();
            if r.size >= BIG { extra.u64(r.size); }
            if r.packed >= BIG { extra.u64(r.packed); }
            if r.offset >= BIG { extra.u64(r.offset); }
            h.clear();
            h.u32(0x0201_4b50); h.u16(0x0300 | 45); h.u16(if extra.0.is_empty() { 20 } else { 45 }); h.u16(0x0800);
            h.u16(r.method); h.u16(r.time.0); h.u16(r.time.1); h.u32(r.crc);
            h.u32(r.packed.min(BIG) as u32); h.u32(r.size.min(BIG) as u32);
            h.u16(r.name.len() as u16); h.u16(if extra.0.is_empty() { 0 } else { extra.0.len() as u16 + 4 });
            h.bytes(&[0u8; 6]);
            h.u32(((if r.dir { 0o040755u32 } else { 0o100644 }) << 16) | if r.dir { 0x10 } else { 0 });
            h.u32(r.offset.min(BIG) as u32); h.bytes(&r.name);
            if !extra.0.is_empty() { h.u16(1); h.u16(extra.0.len() as u16); h.bytes(&extra.0); }
            self.w.write_all(&h.0)?;
            self.pos += h.0.len() as u64;
        }
        let (end, count) = (self.pos, self.records.len() as u64);
        let size = end - start;
        if count >= 0xFFFF || size >= BIG || start >= BIG {
            let mut z = Buf::with_capacity(76);
            z.u32(0x0606_4b50); z.u64(44); z.u16(45); z.u16(45); z.bytes(&[0u8; 8]);
            z.u64(count); z.u64(count); z.u64(size); z.u64(start);
            z.u32(0x0706_4b50); z.u32(0); z.u64(end); z.u32(1);
            self.write_tracked(&z.0)?;
        }
        let mut e = Buf::with_capacity(22);
        e.u32(0x0605_4b50); e.bytes(&[0u8; 4]);
        e.u16(count.min(0xFFFF) as u16); e.u16(count.min(0xFFFF) as u16);
        e.u32(size.min(BIG) as u32); e.u32(start.min(BIG) as u32); e.u16(0);
        self.write_tracked(&e.0)?;
        self.w.flush()?;
        Ok((self.w.into_inner().map_err(|err| err.into_error())?, self.pos))
    }
}

pub fn pack_bytes(build: impl FnOnce(&mut ZipWriter<std::io::Cursor<Vec<u8>>>) -> Result<()>) -> Result<Vec<u8>> {
    let mut z = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    build(&mut z)?;
    Ok(z.finish()?.0.into_inner())
}

#[cfg(not(target_family = "wasm"))]
pub fn write_atomic(out: &Path, prefix: &str, suffix: &str, build: impl FnOnce(&mut ZipWriter<std::fs::File>) -> Result<()>) -> Result<u64> {
    write_via_temp(out, prefix, suffix, |file| {
        let mut z = ZipWriter::new(file);
        build(&mut z)?;
        let (file, total) = z.finish()?;
        file.sync_all()?;
        Ok(total)
    })
}

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: String, pub method: u16, pub crc: u32, pub packed_size: u64,
    pub uncompressed_size: u64, pub local_header_offset: u64, pub is_dir: bool, pub is_symlink: bool,
}

pub struct ZipArchive<R: Read + Seek> { reader: R, file_len: u64, pub entries: Vec<ZipEntry> }

fn u16_le(b: &[u8], at: usize) -> Result<u16> { Ok(u16::from_le_bytes(b.get(at..at + 2).ok_or_else(|| anyhow::anyhow!("zip 文件结构已损坏"))?.try_into()?)) }
fn u32_le(b: &[u8], at: usize) -> Result<u32> { Ok(u32::from_le_bytes(b.get(at..at + 4).ok_or_else(|| anyhow::anyhow!("zip 文件结构已损坏"))?.try_into()?)) }
fn u64_le(b: &[u8], at: usize) -> Result<u64> { Ok(u64::from_le_bytes(b.get(at..at + 8).ok_or_else(|| anyhow::anyhow!("zip 文件结构已损坏"))?.try_into()?)) }

fn find_eocd(tail: &[u8]) -> Option<usize> {
    (0..=tail.len().checked_sub(22)?).rev().find(|&i| {
        tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] && i + 22 + u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize == tail.len()
    })
}

fn locate_cd<R: Read + Seek>(r: &mut R, file_len: u64) -> Result<(u64, u64, u64)> {
    anyhow::ensure!(file_len >= 22, "不是有效的 zip 文件");
    let (fast_len, mut fast_buf) = (file_len.min(512) as usize, [0u8; 512]);
    let fast_start = file_len - fast_len as u64;
    r.seek(SeekFrom::Start(fast_start))?;
    r.read_exact(&mut fast_buf[..fast_len])?;
    let mut slow_buf = Vec::new();
    let (tail, tail_start, eocd_rel) = if let Some(rel) = find_eocd(&fast_buf[..fast_len]) {
        (&fast_buf[..fast_len], fast_start, rel)
    } else if file_len > 512 {
        let slow_len = file_len.min(22 + 65_535) as usize;
        let slow_start = file_len - slow_len as u64;
        slow_buf.resize(slow_len, 0);
        r.seek(SeekFrom::Start(slow_start))?;
        r.read_exact(&mut slow_buf)?;
        (slow_buf.as_slice(), slow_start, find_eocd(&slow_buf).ok_or_else(|| anyhow::anyhow!("不是有效的 zip 文件"))?)
    } else { anyhow::bail!("不是有效的 zip 文件") };
    let eocd_abs = tail_start + eocd_rel as u64;
    let (mut count, mut cd_size, mut cd_offset) = (u64::from(u16_le(tail, eocd_rel + 10)?), u64::from(u32_le(tail, eocd_rel + 12)?), u64::from(u32_le(tail, eocd_rel + 16)?));
    if eocd_abs >= 20 {
        let mut loc = [0u8; 20];
        if eocd_rel >= 20 { loc.copy_from_slice(&tail[eocd_rel - 20..eocd_rel]); } else { r.seek(SeekFrom::Start(eocd_abs - 20))?; r.read_exact(&mut loc)?; }
        if loc[..4] == [0x50, 0x4b, 0x06, 0x07] {
            let z64_off = u64_le(&loc, 8)?;
            anyhow::ensure!(z64_off.checked_add(56).is_some_and(|e| e <= file_len), "Zip64 索引已损坏");
            let mut z64 = [0u8; 56];
            if z64_off >= tail_start && z64_off + 56 <= file_len { z64.copy_from_slice(&tail[(z64_off - tail_start) as usize..(z64_off - tail_start) as usize + 56]); }
            else { r.seek(SeekFrom::Start(z64_off))?; r.read_exact(&mut z64)?; }
            anyhow::ensure!(z64[..4] == [0x50, 0x4b, 0x06, 0x06], "Zip64 目录头无效");
            (count, cd_size, cd_offset) = (u64_le(&z64, 32)?, u64_le(&z64, 40)?, u64_le(&z64, 48)?);
        }
    }
    anyhow::ensure!(count <= MAX_ZIP_ENTRIES as u64, "备份归档包含过多文件条目");
    anyhow::ensure!(cd_size <= MAX_CENTRAL_DIR_BYTES, "备份归档目录区过大");
    anyhow::ensure!(cd_offset.checked_add(cd_size).is_some_and(|end| end <= file_len), "zip 目录区越界");
    Ok((count, cd_size, cd_offset))
}

fn parse_cd_entry(cd: &[u8], pos: usize) -> Result<(ZipEntry, usize)> {
    anyhow::ensure!(pos + 46 <= cd.len() && cd[pos..pos + 4] == [0x50, 0x4b, 0x01, 0x02], "zip 目录条目标记无效");
    let (method, crc, packed_32, uncomp_32) = (u16_le(cd, pos + 10)?, u32_le(cd, pos + 16)?, u32_le(cd, pos + 20)?, u32_le(cd, pos + 24)?);
    let (nl, el, cl, ext_attrs, local_32) = (u16_le(cd, pos + 28)? as usize, u16_le(cd, pos + 30)? as usize, u16_le(cd, pos + 32)? as usize, u32_le(cd, pos + 38)?, u32_le(cd, pos + 42)?);
    let (extra_start, next_pos) = (pos + 46 + nl, pos + 46 + nl + el + cl);
    anyhow::ensure!(next_pos <= cd.len(), "zip 目录条目越界");
    let name = std::str::from_utf8(&cd[pos + 46..extra_start]).map_err(|_| anyhow::anyhow!("zip 条目文件名不是有效的 UTF-8"))?.to_string();
    let (mut uncomp, mut packed, mut local_off) = (u64::from(uncomp_32), u64::from(packed_32), u64::from(local_32));
    if uncomp_32 == u32::MAX || packed_32 == u32::MAX || local_32 == u32::MAX {
        let (extra, mut ep, mut found) = (&cd[extra_start..extra_start + el], 0usize, false);
        while ep + 4 <= extra.len() {
            let (tag, sz) = (u16_le(extra, ep)?, u16_le(extra, ep + 2)? as usize);
            ep += 4;
            anyhow::ensure!(ep + sz <= extra.len(), "zip 扩展字段越界");
            if tag == 0x0001 {
                let (z, mut zp) = (&extra[ep..ep + sz], 0usize);
                if uncomp_32 == u32::MAX { uncomp = u64_le(z, zp)?; zp += 8; }
                if packed_32 == u32::MAX { packed = u64_le(z, zp)?; zp += 8; }
                if local_32 == u32::MAX { local_off = u64_le(z, zp)?; }
                found = true;
                break;
            }
            ep += sz;
        }
        anyhow::ensure!(found, "缺少 Zip64 扩展字段");
    }
    let unix_type = (ext_attrs >> 16) & 0o17_0000;
    let is_dir = name.ends_with('/') || unix_type == 0o04_0000;
    Ok((ZipEntry { name, method, crc, packed_size: packed, uncompressed_size: uncomp, local_header_offset: local_off, is_dir, is_symlink: unix_type == 0o12_0000 }, next_pos))
}

fn verify_and_pump(mut reader: impl Read, entry: &ZipEntry, sink: &mut dyn Write, max_bytes: u64, buf: &mut [u8], allow_zero_crc: bool) -> Result<u64> {
    let (mut crc, mut total) = (flate2::Crc::new(), 0u64);
    loop {
        let n = reader.read(buf)?;
        if n == 0 { break; }
        total = total.checked_add(n as u64).ok_or_else(|| anyhow::anyhow!("解压大小溢出"))?;
        anyhow::ensure!(total <= max_bytes && total <= entry.uncompressed_size, "归档文件 {} 解压后超出声明大小", entry.name);
        crc.update(&buf[..n]);
        sink.write_all(&buf[..n])?;
    }
    anyhow::ensure!(total == entry.uncompressed_size, "归档文件 {} 解压长度不匹配", entry.name);
    anyhow::ensure!((allow_zero_crc && entry.crc == 0) || crc.sum() == entry.crc, "归档文件 {} CRC32 校验失败", entry.name);
    Ok(total)
}

fn stream_entry_raw<R: Read + Seek>(r: &mut R, file_len: u64, entry: &ZipEntry, sink: &mut dyn Write, max_bytes: u64, buf: &mut [u8], allow_zero_crc: bool) -> Result<u64> {
    anyhow::ensure!(entry.uncompressed_size <= max_bytes, "归档文件 {} 体积超出安全限制", entry.name);
    anyhow::ensure!(entry.local_header_offset.checked_add(30).is_some_and(|e| e <= file_len), "zip 本地头越界");
    r.seek(SeekFrom::Start(entry.local_header_offset))?;
    let mut lh = [0u8; 30];
    r.read_exact(&mut lh)?;
    anyhow::ensure!(lh[..4] == [0x50, 0x4b, 0x03, 0x04], "zip 本地头标记无效");
    let data_start = entry.local_header_offset.checked_add(30)
        .and_then(|v| v.checked_add(u64::from(u16_le(&lh, 26).ok()?)))
        .and_then(|v| v.checked_add(u64::from(u16_le(&lh, 28).ok()?)))
        .ok_or_else(|| anyhow::anyhow!("zip 数据偏移溢出"))?;
    anyhow::ensure!(data_start.checked_add(entry.packed_size).is_some_and(|end| end <= file_len), "zip 条目数据越界");
    r.seek(SeekFrom::Start(data_start))?;
    let limited = r.take(entry.packed_size);
    match entry.method {
        0 => verify_and_pump(limited, entry, sink, max_bytes, buf, allow_zero_crc),
        8 => verify_and_pump(flate2::read::DeflateDecoder::new(limited), entry, sink, max_bytes, buf, allow_zero_crc),
        m => anyhow::bail!("不支持的 zip 压缩方式：{m}"),
    }
}

pub fn read_named_entry<R: Read + Seek>(r: &mut R, file_len: u64, target: &str, max_bytes: u64) -> Result<Option<(ZipEntry, Vec<u8>)>> {
    let (count, cd_size, cd_offset) = locate_cd(r, file_len)?;
    let target_bytes = target.as_bytes();
    let scan_cd = |cd: &[u8], partial: bool| -> Result<Option<ZipEntry>> {
        let mut pos = 0usize;
        for _ in 0..count {
            if pos + 46 > cd.len() { return if partial { Ok(None) } else { anyhow::bail!("zip 目录条目截断") }; }
            anyhow::ensure!(cd[pos..pos + 4] == [0x50, 0x4b, 0x01, 0x02], "zip 目录条目标记无效");
            let (nl, el, cl) = (u16_le(cd, pos + 28)? as usize, u16_le(cd, pos + 30)? as usize, u16_le(cd, pos + 32)? as usize);
            let next_pos = pos + 46 + nl + el + cl;
            if next_pos > cd.len() { return if partial { Ok(None) } else { anyhow::bail!("zip 目录条目越界") }; }
            if &cd[pos + 46..pos + 46 + nl] == target_bytes {
                let (entry, _) = parse_cd_entry(cd, pos)?;
                if !entry.is_dir { return Ok(Some(entry)); }
            }
            pos = next_pos;
        }
        Ok(None)
    };
    let (head_len, mut head) = (cd_size.min(1024) as usize, [0u8; 1024]);
    r.seek(SeekFrom::Start(cd_offset))?;
    r.read_exact(&mut head[..head_len])?;
    let mut found = scan_cd(&head[..head_len], cd_size > 1024)?;
    if found.is_none() && cd_size > 1024 {
        let mut full = vec![0u8; cd_size as usize];
        full[..head_len].copy_from_slice(&head[..head_len]);
        r.read_exact(&mut full[head_len..])?;
        found = scan_cd(&full, false)?;
    }
    let Some(entry) = found else { return Ok(None) };
    if entry.is_symlink { return Ok(Some((entry, Vec::new()))); }
    anyhow::ensure!(entry.uncompressed_size <= max_bytes, "归档文件 {} 体积超出安全限制", entry.name);
    if entry.method == 0 && entry.packed_size == entry.uncompressed_size && entry.packed_size <= 3800
        && let Some(rem) = file_len.checked_sub(entry.local_header_offset) && rem >= 30
    {
        let (probe_len, mut probe) = (rem.min(4096) as usize, [0u8; 4096]);
        r.seek(SeekFrom::Start(entry.local_header_offset))?;
        r.read_exact(&mut probe[..probe_len])?;
        anyhow::ensure!(probe[..4] == [0x50, 0x4b, 0x03, 0x04], "zip 本地头标记无效");
        let off = 30 + u16_le(&probe, 26)? as usize + u16_le(&probe, 28)? as usize;
        if off + entry.packed_size as usize <= probe_len {
            let slice = &probe[off..off + entry.packed_size as usize];
            let mut crc = flate2::Crc::new();
            crc.update(slice);
            anyhow::ensure!(crc.sum() == entry.crc, "归档文件 {} CRC32 校验失败", entry.name);
            return Ok(Some((entry, slice.to_vec())));
        }
    }
    let (mut out, mut buf) = (Vec::with_capacity((entry.uncompressed_size.min(max_bytes) as usize).min(1024 * 1024)), [0u8; 4096]);
    stream_entry_raw(r, file_len, &entry, &mut out, max_bytes, &mut buf, false)?;
    Ok(Some((entry, out)))
}

#[cfg(not(target_family = "wasm"))]
impl ZipArchive<std::fs::File> {
    pub fn open_file(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path).with_context(|| format!("打开压缩包失败：{}", path.display()))?;
        let file_len = file.metadata()?.len();
        Self::open(file, file_len)
    }

    pub fn extract_entry_to_file(&mut self, entry: &ZipEntry, dest: &Path, max_bytes: u64) -> Result<u64> {
        write_via_temp(dest, ".omn-restore-", ".tmp", |file| {
            let mut w = BufWriter::with_capacity(64 * 1024, file);
            let n = self.stream_entry(entry, &mut w, max_bytes)?;
            w.flush()?;
            Ok(n)
        })
    }
}

impl<R: Read + Seek> ZipArchive<R> {
    pub fn open(mut reader: R, file_len: u64) -> Result<Self> {
        let (count, cd_size, cd_offset) = locate_cd(&mut reader, file_len)?;
        let mut cd = vec![0u8; cd_size as usize];
        reader.seek(SeekFrom::Start(cd_offset))?;
        reader.read_exact(&mut cd)?;
        let (mut entries, mut pos) = (Vec::with_capacity(count as usize), 0usize);
        for _ in 0..count {
            let (entry, next_pos) = parse_cd_entry(&cd, pos)?;
            entries.push(entry);
            pos = next_pos;
        }
        Ok(Self { reader, file_len, entries })
    }

    pub fn stream_entry(&mut self, entry: &ZipEntry, sink: &mut dyn Write, max_bytes: u64) -> Result<u64> {
        let mut buf = [0u8; 64 * 1024];
        stream_entry_raw(&mut self.reader, self.file_len, entry, sink, max_bytes, &mut buf, false)
    }

    pub fn read_entry_bytes(&mut self, entry: &ZipEntry, max_bytes: u64) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity((entry.uncompressed_size.min(max_bytes) as usize).min(1024 * 1024));
        self.stream_entry(entry, &mut out, max_bytes)?;
        Ok(out)
    }

    pub fn read_entry_bytes_allow_zero_crc(&mut self, entry: &ZipEntry, max_bytes: u64) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity((entry.uncompressed_size.min(max_bytes) as usize).min(1024 * 1024));
        let mut buf = [0u8; 64 * 1024];
        stream_entry_raw(&mut self.reader, self.file_len, entry, &mut out, max_bytes, &mut buf, true)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_stored_deflate_crc_and_tail_seek_lookup() {
        let big_text = "compressible markdown line\n".repeat(400);
        let fake_pdf = vec![0xA5u8; 4096];
        let raw = pack_bytes(|z| {
            z.add_stored_bytes("manifest.json", br#"{"ok":true}"#, 1_700_000_000)?;
            z.add_bytes("notes/a.md", big_text.as_bytes(), 1_700_000_000)?;
            z.add_bytes("assets/doc.pdf", &fake_pdf, 1_700_000_000)
        }).unwrap();

        let (me, mbytes) = read_named_entry(&mut std::io::Cursor::new(raw.as_slice()), raw.len() as u64, "manifest.json", 1024).unwrap().unwrap();
        assert_eq!((me.name.as_str(), me.method, mbytes.as_slice()), ("manifest.json", 0, br#"{"ok":true}"#.as_slice()));

        let mut arc = ZipArchive::open(std::io::Cursor::new(raw.as_slice()), raw.len() as u64).unwrap();
        let md = arc.entries.iter().find(|e| e.name == "notes/a.md").unwrap().clone();
        let pdf = arc.entries.iter().find(|e| e.name == "assets/doc.pdf").unwrap().clone();
        assert!(md.method == 8 && md.packed_size < md.uncompressed_size && pdf.method == 0);
        assert_eq!(arc.read_entry_bytes(&md, 1_000_000).unwrap(), big_text.as_bytes());
        assert_eq!(arc.read_entry_bytes(&pdf, 1_000_000).unwrap(), fake_pdf);

        let mut corrupted = raw.clone();
        corrupted[(pdf.local_header_offset + 30 + pdf.name.len() as u64 + 10) as usize] ^= 0xFF;
        let mut bad = ZipArchive::open(std::io::Cursor::new(corrupted.as_slice()), corrupted.len() as u64).unwrap();
        assert!(bad.read_entry_bytes(&pdf, 1_000_000).unwrap_err().to_string().contains("CRC32"));
    }

    #[test]
    fn path_validation_blocks_traversal_and_absolute_paths() {
        assert_eq!(validate_safe_rel_path("spaces/0/sub\\note.md").unwrap(), "spaces/0/sub/note.md");
        for bad in ["", "/etc/passwd", "\\windows\\sys", "../escape", "a/../../b", "C:/evil", "a/\0b", "."] {
            assert!(validate_safe_rel_path(bad).is_err(), "must reject {bad:?}");
        }
    }
}
