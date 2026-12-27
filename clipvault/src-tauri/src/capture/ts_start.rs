//! Reads where an MPEG-TS segment starts on its run's clock.
//!
//! FFmpeg's concat demuxer moves every file to the end of the previous one,
//! measured by the longest stream. The streams of a segment do not end at the
//! same moment, so that adds 20-30 ms at every join: an audible hiccup every
//! 2 s. The distance between two segments' first timestamps is the exact length
//! to give the first one.

use std::fs::File;
use std::io::Read;
use std::path::Path;

const PACKET: usize = 188;
/// Every stream has started well before this much of a segment (its first
/// keyframe is the only big thing in front of the audio).
const MAX_READ: usize = 8 * 1024 * 1024;
/// MPEG-TS timestamps: 33 bits at 90 kHz (wraps after 26.5 h).
const CLOCK_HZ: f64 = 90_000.0;
const WRAP: u64 = 1 << 33;

/// The PID and presentation timestamp of a packet that begins a PES packet.
fn pes_start(p: &[u8]) -> Option<(u16, u64)> {
    if p.len() != PACKET || p[0] != 0x47 || p[1] & 0x40 == 0 || p[3] & 0x10 == 0 {
        return None;
    }
    let pid = u16::from(p[1] & 0x1f) << 8 | u16::from(p[2]);
    let payload = if p[3] & 0x20 != 0 { 5 + usize::from(p[4]) } else { 4 };
    let d = p.get(payload..)?;
    if d.len() < 14 || d[..3] != [0, 0, 1] || d[7] & 0x80 == 0 {
        return None;
    }
    let b = |i: usize| u64::from(d[i]);
    let pts = (b(9) >> 1 & 7) << 30 | b(10) << 22 | (b(11) >> 1) << 15 | b(12) << 7 | b(13) >> 1;
    Some((pid, pts))
}

/// Earliest first timestamp (90 kHz ticks) over the file's streams, `streams`
/// of which are expected. `None` if they are not all found.
pub fn start_ticks(path: &Path, streams: usize) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; PACKET * 1024];
    let mut first: Vec<(u16, u64)> = Vec::new();
    let mut read = 0;
    while read < MAX_READ {
        let mut n = 0;
        while n < buf.len() {
            match file.read(&mut buf[n..]).ok()? {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            break;
        }
        read += n;
        for (pid, pts) in buf[..n].as_chunks::<PACKET>().0.iter().filter_map(|p| pes_start(p)) {
            if first.iter().all(|(p, _)| *p != pid) {
                first.push((pid, pts));
                if first.len() == streams {
                    return first.iter().map(|(_, t)| *t).min();
                }
            }
        }
    }
    None
}

/// Seconds from one segment start to the next, across a clock wrap.
pub fn seconds_between(from: u64, to: u64) -> f64 {
    (to.wrapping_sub(from) % WRAP) as f64 / CLOCK_HZ
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A TS packet starting a PES packet with `pts`, behind `stuffing` bytes of adaptation field.
    fn packet(pid: u16, pts: u64, stuffing: u8) -> Vec<u8> {
        let mut p = vec![0x47, 0x40 | (pid >> 8) as u8, pid as u8, 0x30, stuffing];
        p.extend(vec![0xff; usize::from(stuffing)]);
        p.extend([0, 0, 1, 0xc0, 0, 0, 0x80, 0x80, 5]);
        p.extend([
            0x21 | (pts >> 29) as u8 & 0x0e,
            (pts >> 22) as u8,
            (pts >> 14) as u8 | 1,
            (pts >> 7) as u8,
            (pts << 1) as u8 | 1,
        ]);
        p.resize(PACKET, 0);
        p
    }

    #[test]
    fn start_is_the_earliest_stream() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.ts");
        let mut table = vec![0x47, 0x40, 0, 0x10, 0, 0, 0xb0];
        table.resize(PACKET, 0xff);
        let big = (1 << 33) - 12_345;
        let data = [table, packet(256, big, 7), packet(257, big - 900, 0), packet(256, 5, 1), packet(258, big - 90, 3)].concat();
        std::fs::write(&path, data).unwrap();
        assert_eq!(start_ticks(&path, 3), Some(big - 900));
        assert_eq!(start_ticks(&path, 4), None, "a stream is missing");
        assert_eq!(start_ticks(&dir.path().join("none.ts"), 1), None);
    }

    #[test]
    fn distance_survives_the_clock_wrap() {
        assert_eq!(seconds_between(90_000, 270_000), 2.0);
        assert_eq!(seconds_between(WRAP - 90_000, 90_000), 2.0);
    }
}
