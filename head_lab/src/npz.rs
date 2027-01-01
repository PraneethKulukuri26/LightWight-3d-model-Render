//! Reads the NumPy .npz files that GNM uses.

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

pub struct Array {
    kind: String,
    pub shape: Vec<usize>,
    bytes: Vec<u8>,
}

pub struct Npz(HashMap<String, Array>);

impl Npz {
    /// Reads the named arrays (all of them when `wanted` is empty).
    pub fn open(path: &Path, wanted: &[&str]) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::read(std::io::BufReader::new(file), wanted)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::read(Cursor::new(bytes), &[])
    }

    fn read<R: Read + Seek>(reader: R, wanted: &[&str]) -> Result<Self, String> {
        let mut zip = zip::ZipArchive::new(reader).map_err(|e| e.to_string())?;
        let mut arrays = HashMap::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().trim_end_matches(".npy").to_string();
            if !wanted.is_empty() && !wanted.contains(&name.as_str()) {
                continue;
            }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            let array = parse_npy(bytes).ok_or_else(|| format!("cannot read array {name}"))?;
            arrays.insert(name, array);
        }
        Ok(Npz(arrays))
    }

    fn get(&self, name: &str, kind: &str) -> Result<&Array, String> {
        let a = self.0.get(name).ok_or_else(|| format!("'{name}' is missing"))?;
        if a.kind.starts_with(kind) { Ok(a) } else { Err(format!("'{name}' has type {}", a.kind)) }
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn shape(&self, name: &str) -> Result<&[usize], String> {
        self.0.get(name).map(|a| a.shape.as_slice()).ok_or_else(|| format!("'{name}' is missing"))
    }

    pub fn floats(&self, name: &str) -> Result<Vec<f32>, String> {
        let a = self.get(name, "<f4")?;
        Ok(a.bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect())
    }

    pub fn ints(&self, name: &str) -> Result<Vec<i32>, String> {
        let a = self.get(name, "<i4")?;
        Ok(a.bytes.chunks_exact(4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).collect())
    }

    pub fn bytes(&self, name: &str) -> Result<&[u8], String> {
        Ok(&self.get(name, "|u1")?.bytes)
    }

    /// NumPy text arrays store four bytes per letter, padded with zeros.
    pub fn strings(&self, name: &str) -> Result<Vec<String>, String> {
        let a = self.get(name, "<U")?;
        let letters: usize = a.kind[2..].parse().map_err(|_| "bad text type".to_string())?;
        Ok(a.bytes
            .chunks_exact(letters.max(1) * 4)
            .map(|text| {
                text.chunks_exact(4)
                    .filter_map(|b| char::from_u32(u32::from_le_bytes(b.try_into().unwrap())))
                    .filter(|c| *c != '\0')
                    .collect()
            })
            .collect())
    }
}

fn parse_npy(mut bytes: Vec<u8>) -> Option<Array> {
    if bytes.get(..6)? != b"\x93NUMPY" {
        return None;
    }
    let (start, length) = if bytes[6] == 1 {
        (10, u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?) as usize)
    } else {
        (12, u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?) as usize)
    };
    let header = std::str::from_utf8(bytes.get(start..start + length)?).ok()?.to_string();
    if header.contains("'fortran_order': True") {
        return None;
    }
    let kind = header.split("'descr': '").nth(1)?.split('\'').next()?.to_string();
    let shape: Vec<usize> = header
        .split("'shape': (")
        .nth(1)?
        .split(')')
        .next()?
        .split(',')
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    bytes.drain(..start + length);
    let item = match kind.get(1..2)? {
        "U" => kind[2..].parse::<usize>().ok()? * 4,
        _ => kind[2..].parse().ok()?,
    };
    (bytes.len() == shape.iter().product::<usize>() * item).then_some(Array { kind, shape, bytes })
}
