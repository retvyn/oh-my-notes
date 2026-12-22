use base64::Engine;
use super::image::mime;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneDataError {
    NoScene,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EncodedData { pub encoded: String, pub compressed: bool, pub version: Option<String> }

pub fn to_byte_string(bytes: &[u8]) -> String { bytes.iter().map(|&b| b as char).collect() }
pub fn byte_string_to_bytes(s: &str) -> Option<Vec<u8>> { s.chars().map(|c| u8::try_from(c as u32).ok()).collect() }

pub fn encode(text: &str, compress: bool) -> EncodedData {
    let encoded = if compress { to_byte_string(&miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6)) } else { to_byte_string(text.as_bytes()) };
    EncodedData { encoded, compressed: compress, version: Some("1".into()) }
}

pub fn decode(d: &EncodedData) -> Result<String, String> {
    let bytes = byte_string_to_bytes(&d.encoded).ok_or("decode: not a byte string")?;
    let bytes = if d.compressed { miniz_oxide::inflate::decompress_to_vec_zlib(&bytes).map_err(|e| format!("inflate: {e:?}"))? } else { bytes };
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub fn encoded_to_json(d: &EncodedData) -> String {
    let mut out = String::from("{");
    if let Some(v) = &d.version { out.push_str(&format!("\"version\":{},", Value::from(v.as_str()))); }
    out.push_str(&format!("\"encoding\":\"bstring\",\"compressed\":{},\"encoded\":{}}}", d.compressed, Value::from(d.encoded.as_str())));
    out
}

fn decode_encoded_json(json: &str) -> Result<String, SceneDataError> {
    let v: Value = serde_json::from_str(json).map_err(|_| SceneDataError::Failed)?;
    let Some(o) = v.as_object() else { return Err(SceneDataError::Failed) };
    if !o.contains_key("encoded") {
        return if o.get("type").and_then(Value::as_str) == Some(super::consts::EXPORT_DATA_TYPE_EXCALIDRAW) { Ok(json.into()) } else { Err(SceneDataError::Failed) };
    }
    if o.get("encoding").and_then(Value::as_str) != Some("bstring") { return Err(SceneDataError::Failed); }
    let d = EncodedData {
        encoded: o.get("encoded").and_then(Value::as_str).ok_or(SceneDataError::Failed)?.into(),
        compressed: o.get("compressed").and_then(Value::as_bool).unwrap_or(false),
        version: o.get("version").and_then(Value::as_str).map(str::to_owned),
    };
    decode(&d).map_err(|_| SceneDataError::Failed)
}

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

pub fn png_chunks(png: &[u8]) -> Result<Vec<([u8; 4], Vec<u8>)>, String> {
    if !png.starts_with(&PNG_SIGNATURE) { return Err("Invalid .png file header".into()); }
    let mut out = vec![];
    let mut i = 8;
    while i + 8 <= png.len() {
        let len = u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
        let name: [u8; 4] = png[i + 4..i + 8].try_into().unwrap();
        let end = i + 8 + len;
        if end + 4 > png.len() { return Err("Truncated .png chunk".into()); }
        out.push((name, png[i + 8..end].to_vec()));
        i = end + 4;
        if &name == b"IEND" { break; }
    }
    Ok(out)
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 { c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 }; }
    }
    !c
}

pub fn encode_png_chunks(chunks: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = PNG_SIGNATURE.to_vec();
    for (name, data) in chunks {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(name);
        out.extend(data);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }
    out
}

pub fn get_text_chunk(png: &[u8]) -> Option<(String, String)> {
    let chunks = png_chunks(png).ok()?;
    let (_, data) = chunks.iter().find(|(n, _)| n == b"tEXt")?;
    let nul = data.iter().position(|&b| b == 0)?;
    Some((to_byte_string(&data[..nul]), to_byte_string(&data[nul + 1..])))
}

pub fn encode_png_metadata(png: &[u8], metadata: &str) -> Result<Vec<u8>, String> {
    let mut chunks = png_chunks(png)?;
    let text = encoded_to_json(&encode(metadata, true));
    let mut data: Vec<u8> = mime::EXCALIDRAW.bytes().collect();
    data.push(0);
    data.extend(text.chars().map(|c| c as u32 as u8));
    let key = &data[..mime::EXCALIDRAW.len() + 1];
    chunks.retain(|(name, bytes)| name != b"tEXt" || !bytes.starts_with(key));
    let at = chunks.iter().position(|(name, _)| name == b"tEXt" || name == b"IEND").unwrap_or(chunks.len());
    chunks.insert(at, (*b"tEXt", data));
    Ok(encode_png_chunks(&chunks))
}

pub fn decode_png_metadata(png: &[u8]) -> Result<String, SceneDataError> {
    let mut error = SceneDataError::NoScene;
    for (name, data) in png_chunks(png).map_err(|_| SceneDataError::NoScene)?.into_iter().rev() {
        if name != *b"tEXt" { continue }
        let Some(payload) = data.strip_prefix(mime::EXCALIDRAW.as_bytes()).and_then(|s| s.strip_prefix(&[0])) else { continue };
        match decode_encoded_json(&to_byte_string(payload)) {
            Ok(scene) => return Ok(scene),
            Err(e) => error = e,
        }
    }
    Err(error)
}

pub fn encode_svg_base64_payload(payload: &str) -> String {
    let json = encoded_to_json(&encode(payload, true));
    let bytes: Vec<u8> = json.chars().map(|c| c as u32 as u8).collect();
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("<!-- payload-type:{} --><!-- payload-version:2 --><!-- payload-start -->{b64}<!-- payload-end -->", mime::EXCALIDRAW)
}

pub fn decode_svg_base64_payload(svg: &str) -> Result<String, SceneDataError> {
    if !svg.contains(&format!("payload-type:{}", mime::EXCALIDRAW)) { return Err(SceneDataError::NoScene); }
    let re = regex::Regex::new(r"<!-- payload-start -->\s*([A-Za-z0-9+/=\s]+?)\s*<!-- payload-end -->").unwrap();
    let Some(m) = re.captures(svg) else { return Err(SceneDataError::NoScene) };
    let version = regex::Regex::new(r"<!-- payload-version:(\d+) -->").unwrap().captures(svg).map_or("1".to_string(), |c| c[1].to_string());
    let bytes = base64::engine::general_purpose::STANDARD.decode(m[1].split_ascii_whitespace().collect::<String>()).map_err(|_| SceneDataError::Failed)?;
    let json = if version != "1" { to_byte_string(&bytes) } else { String::from_utf8(bytes).map_err(|_| SceneDataError::Failed)? };
    decode_encoded_json(&json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::image::{get_mime_type, normalize_file_mime_type};
    use crate::board::restore::{RestoreOpts, load_file, load_from_blob, load_scene};

    fn minimal_png() -> Vec<u8> {
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        encode_png_chunks(&[(*b"IHDR", ihdr), (*b"IEND", vec![])])
    }

    #[test]
    fn png_svg_and_bom_board_imports_work() {
        let scene_v1 = r#"{"type":"excalidraw","version":2,"elements":[],"appState":{},"files":{}}"#;
        let scene_v2 = r#"{"type":"excalidraw","version":2,"elements":[{"id":"a"}],"appState":{},"files":{}}"#;
        let mut chunks = png_chunks(&minimal_png()).unwrap();
        chunks.insert(1, (*b"tEXt", b"Software\0Photoshop".to_vec()));
        let base = encode_png_chunks(&chunks);
        let with_v1 = encode_png_metadata(&base, scene_v1).unwrap();
        assert_eq!(decode_png_metadata(&with_v1).unwrap(), scene_v1);
        let with_v2 = encode_png_metadata(&with_v1, scene_v2).unwrap();
        assert_eq!(decode_png_metadata(&with_v2).unwrap(), scene_v2);
        let out_chunks = png_chunks(&with_v2).unwrap();
        let excal_count = out_chunks.iter().filter(|(n, d)| n == b"tEXt" && d.starts_with(mime::EXCALIDRAW.as_bytes())).count();
        assert_eq!(excal_count, 1);

        let payload = encode_svg_base64_payload(scene_v1);
        let wrapped = payload.replace("<!-- payload-start -->", "<!-- payload-start -->\n  ").replace("<!-- payload-end -->", "\n<!-- payload-end -->");
        let svg = format!("<svg>{wrapped}</svg>");
        assert_eq!(decode_svg_base64_payload(&svg).unwrap(), scene_v1);

        assert_eq!(get_mime_type("Drawing.PNG"), mime::PNG);
        assert_eq!(get_mime_type("Board.EXCALIDRAW"), mime::JSON);
        assert_eq!(normalize_file_mime_type("DRAWING.PNG", "application/octet-stream", &with_v2), mime::PNG);
        assert_eq!(normalize_file_mime_type("Board.EXCALIDRAW", "", b"{}"), mime::EXCALIDRAW);

        let bom_scene = format!("\u{feff}{scene_v1}");
        assert!(load_file(&bom_scene, &RestoreOpts::default()).is_ok());
        assert!(load_scene(&bom_scene, &RestoreOpts::default()).is_ok());
        assert!(load_from_blob(bom_scene.as_bytes(), "application/octet-stream", "Board.EXCALIDRAW", None, None, &RestoreOpts::default()).is_ok());
    }
}
