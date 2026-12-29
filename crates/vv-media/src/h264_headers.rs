//! Correction of the H.264 headers FFmpeg writes for a Vulkan encoder.
//!
//! Where the driver supports scaling matrices FFmpeg declares the standard
//! default ones in the SPS. AMD's Windows driver then quantizes with flat ones
//! all the same, and every residual decodes to a fraction of its value.

/// `stream` (Annex B) with flat scaling matrices declared in its SPSs in place
/// of the default ones; `None` if there is nothing to change.
pub(crate) fn with_flat_scaling(stream: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(stream.len());
    let mut changed = false;
    let mut from = 0;
    while let Some(nal) = next_nal(stream, from) {
        out.extend_from_slice(&stream[from..nal]);
        let end = next_nal(stream, nal).map_or(stream.len(), |next| next - START_CODE.len());
        // `end` may leave a zero of a four-byte start code: it is trailing.
        let zeros = stream[nal..end].iter().rev().take_while(|b| **b == 0);
        let end = end - zeros.count();
        match flat_sps(&stream[nal..end]) {
            Some(sps) => {
                out.extend(sps);
                changed = true;
            }
            None => out.extend_from_slice(&stream[nal..end]),
        }
        from = end;
    }
    out.extend_from_slice(&stream[from..]);
    changed.then_some(out)
}

const START_CODE: [u8; 3] = [0, 0, 1];
const SPS: u8 = 7;
/// The profiles whose SPS carries the chroma format and the matrices.
const HIGH_PROFILES: [u32; 5] = [100, 110, 122, 244, 44];

/// Where the next NAL unit starts, after its start code.
fn next_nal(stream: &[u8], from: usize) -> Option<usize> {
    stream[from..]
        .windows(START_CODE.len())
        .position(|w| w == START_CODE)
        .map(|i| from + i + START_CODE.len())
}

fn flat_sps(nal: &[u8]) -> Option<Vec<u8>> {
    let (&header, escaped) = nal.split_first()?;
    if header & 0x1f != SPS {
        return None;
    }
    let bits = to_bits(&unescape(escaped));
    let mut reader = Reader {
        bits: &bits,
        pos: 0,
    };
    let profile = reader.read(8)?;
    if !HIGH_PROFILES.contains(&profile) {
        return None;
    }
    reader.read(16)?; // constraints and level
    reader.exp_golomb()?; // seq_parameter_set_id
    if reader.exp_golomb()? == 3 {
        return None;
    }
    reader.exp_golomb()?; // bit_depth_luma_minus8
    reader.exp_golomb()?; // bit_depth_chroma_minus8
    reader.read(1)?; // qpprime_y_zero_transform_bypass_flag
    let matrices = reader.pos;
    // Present, with none of the eight lists: all fall back to the default.
    if reader.read(1 + 8)? != 1 << 8 {
        return None;
    }
    let stop = bits.iter().rposition(|&bit| bit)?;
    let mut flat = bits[..matrices].to_vec();
    flat.push(false);
    flat.extend_from_slice(bits.get(reader.pos..=stop)?);
    let mut sps = vec![header];
    sps.extend(escape(&to_bytes(&flat)));
    Some(sps)
}

struct Reader<'a> {
    bits: &'a [bool],
    pos: usize,
}

impl Reader<'_> {
    fn read(&mut self, count: usize) -> Option<u32> {
        let bits = self.bits.get(self.pos..self.pos + count)?;
        self.pos += count;
        Some(bits.iter().fold(0, |value, &bit| value << 1 | bit as u32))
    }

    fn exp_golomb(&mut self) -> Option<u32> {
        let zeros = self.bits.get(self.pos..)?.iter().position(|&bit| bit)?;
        if zeros > 30 {
            return None;
        }
        self.pos += zeros;
        Some(self.read(zeros + 1)? - 1)
    }
}

fn to_bits(bytes: &[u8]) -> Vec<bool> {
    bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |i| byte >> i & 1 == 1))
        .collect()
}

fn to_bytes(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(0, |byte, (i, &bit)| byte | (bit as u8) << (7 - i))
        })
        .collect()
}

/// Without the 3 that keeps start codes out of a NAL unit.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &byte in data {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

fn escape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 4);
    let mut zeros = 0;
    for &byte in data {
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

#[cfg(test)]
#[path = "tests/h264_headers.rs"]
mod tests;
