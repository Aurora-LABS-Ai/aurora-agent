//! Reads a `.tzf` speech model: settings, texts, weights and word pieces.
//!
//! Layout, little endian, strings as u16 length + UTF-8:
//!   "TZF" + version digit
//!   u32 count, then (string, i32) settings
//!   u32 count, then (string, string) texts
//!   u32 count, then tensors: string name, u8 packed, u8 rank, u32 dims...
//!     plain:  aligned f32 values
//!     packed: u8 bits (4 or 8), u32 group, u8 half-precision scales,
//!             aligned codes, aligned scales (one per `group` codes of a row)
//!   u32 count, then word pieces
//! "Aligned" is to 4 bytes from the start of the file.

use std::collections::HashMap;
use std::path::Path;

pub type Result<T> = std::result::Result<T, String>;

pub struct Tensor {
    pub dims: Vec<usize>,
    pub values: Vec<f32>,
}

pub struct ModelFile {
    pub numbers: HashMap<String, i32>,
    pub texts: HashMap<String, String>,
    tensors: HashMap<String, Tensor>,
    pub pieces: Vec<String>,
}

impl ModelFile {
    pub fn open(path: &Path) -> Result<ModelFile> {
        let bytes = std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let mut cursor = Cursor { bytes: &bytes, at: 0 };
        let magic = cursor.take(4)?;
        if !magic.starts_with(b"TZF") || !(b'3'..=b'7').contains(&magic[3]) {
            return Err("this is not a speech model this version can read".into());
        }
        let numbers = (0..cursor.u32()?).map(|_| Ok((cursor.text()?, cursor.u32()? as i32))).collect::<Result<_>>()?;
        let texts = (0..cursor.u32()?).map(|_| Ok((cursor.text()?, cursor.text()?))).collect::<Result<_>>()?;
        let tensors = (0..cursor.u32()?).map(|_| Ok((cursor.text()?, cursor.tensor()?))).collect::<Result<_>>()?;
        let pieces = (0..cursor.u32()?).map(|_| cursor.text()).collect::<Result<_>>()?;
        Ok(ModelFile { numbers, texts, tensors, pieces })
    }

    pub fn number(&self, name: &str) -> Result<usize> {
        self.numbers
            .get(name)
            .and_then(|&value| usize::try_from(value).ok())
            .ok_or_else(|| format!("the speech model has no setting {name}"))
    }

    pub fn has(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    /// Moves a tensor out of the file; each is used once.
    pub fn tensor(&mut self, name: &str) -> Result<Tensor> {
        self.tensors.remove(name).ok_or_else(|| format!("the speech model has no part {name}"))
    }

    pub fn values(&mut self, name: &str, count: usize) -> Result<Vec<f32>> {
        let tensor = self.tensor(name)?;
        if tensor.values.len() != count {
            return Err(format!("{name} has {} values, expected {count}", tensor.values.len()));
        }
        Ok(tensor.values)
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(count).filter(|&end| end <= self.bytes.len());
        let end = end.ok_or("the speech model file is incomplete; download it again")?;
        let part = &self.bytes[self.at..end];
        self.at = end;
        Ok(part)
    }

    fn align(&mut self) -> Result<()> {
        self.take(self.at.wrapping_neg() % 4).map(|_| ())
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }

    fn text(&mut self) -> Result<String> {
        let length = u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as usize;
        String::from_utf8(self.take(length)?.to_vec()).map_err(|_| "the speech model file is damaged; download it again".into())
    }

    fn tensor(&mut self) -> Result<Tensor> {
        let packed = self.u8()? == 1;
        let rank = self.u8()? as usize;
        let dims = (0..rank).map(|_| self.u32()).collect::<Result<Vec<_>>>()?;
        let count = dims.iter().try_fold(1usize, |total, &dim| total.checked_mul(dim)).ok_or("a speech model part is too large")?;
        let values = if packed { self.packed(&dims, count)? } else { self.floats(count)? };
        Ok(Tensor { dims, values })
    }

    fn floats(&mut self, count: usize) -> Result<Vec<f32>> {
        self.align()?;
        let raw = self.take(count.checked_mul(4).ok_or("a speech model part is too large")?)?;
        Ok(raw.chunks_exact(4).map(|part| f32::from_le_bytes(part.try_into().unwrap())).collect())
    }

    fn packed(&mut self, dims: &[usize], count: usize) -> Result<Vec<f32>> {
        let (bits, group, half) = (self.u8()?, self.u32()?, self.u8()? == 1);
        let rows = dims.first().copied().unwrap_or(0);
        if rows == 0 || count == 0 || group == 0 || !matches!(bits, 4 | 8) {
            return Err("the speech model file is damaged; download it again".into());
        }
        let columns = count / rows;
        // Rows are filled up to whole groups; the filling is not part of the tensor.
        let stored = columns.div_ceil(group) * group;
        self.align()?;
        let codes = self.take(if bits == 8 { rows * stored } else { (rows * stored).div_ceil(2) })?;
        let groups = rows * stored / group;
        let scales = if half {
            self.align()?;
            self.take(groups * 2)?.chunks_exact(2).map(|part| half_to_f32(u16::from_le_bytes(part.try_into().unwrap()))).collect()
        } else {
            self.floats(groups)?
        };
        let mut values = Vec::with_capacity(count);
        for row in 0..rows {
            for column in 0..columns {
                let at = row * stored + column;
                let code = match bits {
                    8 => codes[at] as i8 as f32,
                    _ => ((codes[at / 2] >> (4 * (at % 2))) & 15) as f32 - 8.0,
                };
                values.push(code * scales[at / group]);
            }
        }
        Ok(values)
    }
}

fn half_to_f32(half: u16) -> f32 {
    let sign = if half >> 15 == 1 { -1.0 } else { 1.0 };
    let (exponent, fraction) = ((half >> 10 & 31) as i32, (half & 1023) as f32 / 1024.0);
    match exponent {
        0 => sign * fraction * 2f32.powi(-14),
        31 => f32::NAN,
        _ => sign * (1.0 + fraction) * 2f32.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision_scales() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
    }

    #[test]
    fn four_bit_rows_drop_their_filling() {
        // Two rows of three values, stored as four; one scale per row.
        let mut bytes = vec![4u8, 4, 0, 0, 0, 0, 0, 0];
        bytes.extend([0x98, 0x07, 0x7a, 0x0f]); // codes 0 1 -1 (fill) | 2 -1 7 (fill)
        bytes.extend(0.5f32.to_le_bytes());
        bytes.extend(2.0f32.to_le_bytes());
        let mut cursor = Cursor { bytes: &bytes, at: 0 };
        assert_eq!(cursor.packed(&[2, 3], 6).unwrap(), [0.0, 0.5, -0.5, 4.0, -2.0, 14.0]);
    }

    #[test]
    fn a_short_file_is_an_error() {
        assert!(Cursor { bytes: &[1, 2], at: 0 }.u32().is_err());
    }
}
