//! A recorded H.264 stream. Vulna can't decode it, so a moment of it is
//! served as a *clip*: the codec configuration and the packets from the last
//! key frame up to that moment, which the panel decodes to show the frame.

use std::{collections::VecDeque, sync::Arc};

use bytes::{BufMut, Bytes, BytesMut};

use crate::{recording::Pick, types::RecordingInfo};

/// Starts every clip.
pub const CLIP_MAGIC: &[u8; 4] = b"VCLP";
const CLIP_VERSION: u8 = 1;

/// How the stream is encoded, from its configuration packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoConfig {
    /// Unix milliseconds it arrived.
    pub at_ms: u64,
    /// The codec string a browser's video decoder takes, such as `avc1.640028`.
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// SPS and PPS, in Annex B form.
    pub data: Bytes,
}

/// One encoded frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// Unix milliseconds it arrived.
    pub at_ms: u64,
    pub key: bool,
    pub data: Bytes,
}

/// The browser codec string for an H.264 stream whose configuration is
/// `config` (Annex B), from its sequence parameter set.
#[must_use]
pub fn h264_codec(config: &[u8]) -> Option<String> {
    let mut rest = config;
    while let Some(start) = find_start_code(rest) {
        rest = &rest[start..];
        let nal = rest.first()?;
        if nal & 0x1f == 7 {
            let sps = rest.get(1..4)?;
            return Some(format!("avc1.{:02x}{:02x}{:02x}", sps[0], sps[1], sps[2]));
        }
    }
    None
}

/// The picture size an H.264 configuration (Annex B) declares in its
/// sequence parameter set, cropping included.
#[must_use]
pub fn h264_size(config: &[u8]) -> Option<(u32, u32)> {
    let mut rest = config;
    while let Some(start) = find_start_code(rest) {
        rest = &rest[start..];
        if rest.first()? & 0x1f == 7 {
            let end = find_start_code(&rest[1..]).map_or(rest.len(), |at| 1 + at - 3);
            return sps_size(&rest[1..end]);
        }
    }
    None
}

/// Reads an SPS's size (ITU-T H.264, 7.3.2.1.1). `sps` comes after the NAL
/// header, emulation prevention bytes and all.
fn sps_size(sps: &[u8]) -> Option<(u32, u32)> {
    let mut rbsp = Vec::with_capacity(sps.len());
    let mut zeros = 0;
    for &byte in sps {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        rbsp.push(byte);
    }
    let mut bits = Bits { data: &rbsp, at: 0 };
    let profile = bits.u(8)?;
    bits.u(16)?; // constraint flags, level
    bits.ue()?; // seq_parameter_set_id
    let mut chroma = 1;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma = bits.ue()?;
        if chroma == 3 {
            bits.u(1)?;
        }
        bits.ue()?;
        bits.ue()?;
        bits.u(1)?;
        if bits.u(1)? == 1 {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.u(1)? == 1 {
                    bits.skip_scaling_list(if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.ue()?; // log2_max_frame_num_minus4
    match bits.ue()? {
        0 => {
            bits.ue()?;
        }
        1 => {
            bits.u(1)?;
            bits.se()?;
            bits.se()?;
            for _ in 0..bits.ue()? {
                bits.se()?;
            }
        }
        _ => {}
    }
    bits.ue()?; // max_num_ref_frames
    bits.u(1)?;
    let width_mbs = bits.ue()? + 1;
    let height_units = bits.ue()? + 1;
    let frame_mbs_only = bits.u(1)?;
    if frame_mbs_only == 0 {
        bits.u(1)?;
    }
    bits.u(1)?;
    let crop = if bits.u(1)? == 1 {
        [bits.ue()?, bits.ue()?, bits.ue()?, bits.ue()?]
    } else {
        [0; 4]
    };
    let (sub_width, sub_height) = match chroma {
        0 | 3 => (1, 1),
        2 => (2, 1),
        _ => (2, 2),
    };
    let crop_x = sub_width;
    let crop_y = sub_height * (2 - frame_mbs_only);
    let width = (width_mbs * 16).checked_sub((crop[0] + crop[1]) * crop_x)?;
    let height =
        ((2 - frame_mbs_only) * height_units * 16).checked_sub((crop[2] + crop[3]) * crop_y)?;
    (width > 0 && height > 0).then_some((width, height))
}

/// Reads a bit string most significant bit first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut value = 0u32;
        for _ in 0..n {
            let byte = self.data.get(self.at / 8)?;
            value = (value << 1) | u32::from((byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// Exp-Golomb, unsigned.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.u(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.u(zeros)?)
    }

    /// Exp-Golomb, signed.
    fn se(&mut self) -> Option<i64> {
        let k = i64::from(self.ue()?);
        Some(if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) })
    }

    fn skip_scaling_list(&mut self, size: usize) -> Option<()> {
        let (mut last, mut next) = (8i64, 8i64);
        for _ in 0..size {
            if next != 0 {
                next = (last + self.se()? + 256) % 256;
            }
            if next != 0 {
                last = next;
            }
        }
        Some(())
    }
}

/// The offset just past the next `00 00 01` start code.
fn find_start_code(data: &[u8]) -> Option<usize> {
    data.windows(3)
        .position(|w| w == [0, 0, 1])
        .map(|at| at + 3)
}

/// Packets in arrival order within a byte budget, cut at key frames so the
/// oldest one kept can always be decoded.
#[derive(Debug)]
pub struct VideoRecording {
    configs: VecDeque<Arc<VideoConfig>>,
    packets: VecDeque<Arc<Packet>>,
    bytes: usize,
    budget: usize,
}

impl VideoRecording {
    #[must_use]
    pub fn with_budget(budget: usize) -> Self {
        Self {
            configs: VecDeque::new(),
            packets: VecDeque::new(),
            bytes: 0,
            budget,
        }
    }

    /// Adds a configuration for the packets after it. Times are what pairs
    /// a packet with its configuration, so a configuration is timed after
    /// every packet before it, and every packet after it no earlier.
    pub fn push_config(&mut self, mut config: VideoConfig) -> Arc<VideoConfig> {
        if let Some(last) = self.packets.back() {
            config.at_ms = config.at_ms.max(last.at_ms + 1);
        }
        if let Some(last) = self.configs.back() {
            config.at_ms = config.at_ms.max(last.at_ms);
        }
        let config = Arc::new(config);
        self.configs.push_back(Arc::clone(&config));
        config
    }

    /// Adds a packet. Packets before the first configuration, or before the
    /// first key frame after it, can't be decoded and are dropped.
    pub fn push(&mut self, mut packet: Packet) -> Option<Arc<Packet>> {
        let config = self.configs.back()?;
        if !packet.key && self.packets.back().is_none_or(|p| p.at_ms < config.at_ms) {
            return None;
        }
        packet.at_ms = packet.at_ms.max(config.at_ms);
        if let Some(last) = self.packets.back() {
            packet.at_ms = packet.at_ms.max(last.at_ms);
        }
        let packet = Arc::new(packet);
        self.bytes += packet.data.len();
        self.packets.push_back(Arc::clone(&packet));
        self.evict();
        Some(packet)
    }

    fn evict(&mut self) {
        while self.bytes > self.budget && self.packets.len() > 1 {
            // Let go of a whole group of pictures, up to the next key frame.
            let next_key = self.packets.iter().skip(1).position(|p| p.key);
            let Some(next_key) = next_key else { break };
            for _ in 0..=next_key {
                if let Some(old) = self.packets.pop_front() {
                    self.bytes -= old.data.len();
                }
            }
        }
        // Configurations older than the one the first packet needs go too.
        if let Some(first) = self.packets.front() {
            while self.configs.len() > 1 && self.configs[1].at_ms <= first.at_ms {
                self.configs.pop_front();
            }
        }
    }

    #[must_use]
    pub fn latest(&self) -> Option<Arc<Packet>> {
        self.packets.back().cloned()
    }

    /// The newest configuration.
    #[must_use]
    pub fn latest_config(&self) -> Option<Arc<VideoConfig>> {
        self.configs.back().cloned()
    }

    /// The configuration in force now, and the packets since the last key
    /// frame: what a viewer joining now has to decode first.
    #[must_use]
    pub fn since_key(&self) -> Option<(Arc<VideoConfig>, Vec<Arc<Packet>>)> {
        let key = self.packets.iter().rposition(|p| p.key)?;
        let config = self.config_for(self.packets[key].at_ms)?;
        Some((config, self.packets.range(key..).cloned().collect()))
    }

    fn config_for(&self, at_ms: u64) -> Option<Arc<VideoConfig>> {
        self.configs
            .iter()
            .rev()
            .find(|c| c.at_ms <= at_ms)
            .or_else(|| self.configs.front())
            .cloned()
    }

    /// A clip ending at the frame `pick` chooses around `at_ms`.
    #[must_use]
    pub fn clip(&self, at_ms: u64, pick: Pick) -> Option<(u64, Bytes)> {
        let end = match pick {
            Pick::At => self
                .packets
                .partition_point(|p| p.at_ms <= at_ms)
                .checked_sub(1)?,
            Pick::Prev => self
                .packets
                .partition_point(|p| p.at_ms < at_ms)
                .checked_sub(1)?,
            Pick::Next => self.packets.partition_point(|p| p.at_ms <= at_ms),
        };
        let last = self.packets.get(end)?;
        let key = self.packets.range(..=end).rposition(|p| p.key)?;
        let config = self.config_for(self.packets[key].at_ms)?;
        let packets: Vec<&Arc<Packet>> = self.packets.range(key..=end).collect();
        Some((
            last.at_ms,
            encode_clip(&config, packets.into_iter().map(AsRef::as_ref)),
        ))
    }

    #[must_use]
    pub fn info(&self) -> RecordingInfo {
        RecordingInfo {
            frames: u32::try_from(self.packets.len()).unwrap_or(u32::MAX),
            bytes: self.bytes as u64,
            from_ms: self.packets.front().map(|p| p.at_ms),
            to_ms: self.packets.back().map(|p| p.at_ms),
        }
    }
}

/// A clip on the wire: `VCLP`, a version byte, the codec string (length
/// byte, then ASCII), width and height (`u32`, little-endian), the
/// configuration (`u32` length, then bytes), the packet count (`u32`), then
/// each packet as its time (`u64` Unix milliseconds), a key frame byte, its
/// length (`u32`) and its bytes. The last packet is the frame shown.
#[must_use]
pub fn encode_clip<'a>(config: &VideoConfig, packets: impl Iterator<Item = &'a Packet>) -> Bytes {
    let packets: Vec<&Packet> = packets.collect();
    let size = 32
        + config.codec.len()
        + config.data.len()
        + packets.iter().map(|p| p.data.len() + 13).sum::<usize>();
    let mut out = BytesMut::with_capacity(size);
    out.put_slice(CLIP_MAGIC);
    out.put_u8(CLIP_VERSION);
    let codec = &config.codec.as_bytes()[..config.codec.len().min(255)];
    out.put_u8(u8::try_from(codec.len()).unwrap_or(u8::MAX));
    out.put_slice(codec);
    out.put_u32_le(config.width);
    out.put_u32_le(config.height);
    out.put_u32_le(u32::try_from(config.data.len()).unwrap_or(u32::MAX));
    out.put_slice(&config.data);
    out.put_u32_le(u32::try_from(packets.len()).unwrap_or(u32::MAX));
    for packet in packets {
        out.put_u64_le(packet.at_ms);
        out.put_u8(u8::from(packet.key));
        out.put_u32_le(u32::try_from(packet.data.len()).unwrap_or(u32::MAX));
        out.put_slice(&packet.data);
    }
    out.freeze()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_size_from_the_sps() {
        // From an iOS Simulator's stream at half scale: High profile, cropped.
        let config = [
            &[0, 0, 0, 1, 0x27][..],
            &hex("640020ac13147026029792a6a040405483c20109e0"),
            &[0, 0, 0, 1, 0x28, 0xee, 0x3c, 0xb0],
        ]
        .concat();
        assert_eq!(h264_size(&config), Some((602, 1310)));
        assert_eq!(h264_size(&[0, 0, 1, 0x28, 0xee]), None, "no SPS");
        assert_eq!(h264_size(&[0, 0, 1, 0x27, 0x64]), None, "cut short");
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    const SPS: &[u8] = &[
        0, 0, 0, 1, 0x67, 0x64, 0x00, 0x28, 0xac, 0, 0, 0, 1, 0x68, 0xee,
    ];

    fn config(at_ms: u64) -> VideoConfig {
        VideoConfig {
            at_ms,
            codec: "avc1.640028".into(),
            width: 720,
            height: 1280,
            data: Bytes::from_static(SPS),
        }
    }

    fn packet(at_ms: u64, key: bool, size: usize) -> Packet {
        Packet {
            at_ms,
            key,
            data: Bytes::from(vec![1; size]),
        }
    }

    #[test]
    fn reads_the_codec_from_the_sps() {
        assert_eq!(h264_codec(SPS).as_deref(), Some("avc1.640028"));
        assert_eq!(
            h264_codec(&[0, 0, 1, 0x67, 0x42, 0xc0, 0x1f]).as_deref(),
            Some("avc1.42c01f")
        );
        assert_eq!(h264_codec(&[0, 0, 1, 0x68, 1, 2, 3]), None);
        assert_eq!(h264_codec(&[0, 0, 1, 0x67, 1]), None);
        assert_eq!(h264_codec(&[]), None);
    }

    #[test]
    fn clips_start_at_a_key_frame() {
        let mut rec = VideoRecording::with_budget(1 << 20);
        assert!(
            rec.push(packet(1, true, 10)).is_none(),
            "no configuration yet"
        );
        rec.push_config(config(5));
        assert!(rec.push(packet(6, false, 10)).is_none(), "no key frame yet");
        for (at, key) in [
            (10, true),
            (20, false),
            (30, false),
            (40, true),
            (50, false),
        ] {
            rec.push(packet(at, key, 10)).unwrap();
        }
        let (at, clip) = rec.clip(35, Pick::At).unwrap();
        assert_eq!(at, 30);
        assert_eq!(&clip[..4], CLIP_MAGIC);
        // Packets 10, 20, 30: three of them after the header.
        let header = 4 + 1 + 1 + 11 + 4 + 4 + 4 + SPS.len();
        assert_eq!(
            u32::from_le_bytes(clip[header..header + 4].try_into().unwrap()),
            3
        );
        assert_eq!(clip.len(), header + 4 + 3 * (13 + 10));

        assert_eq!(rec.clip(40, Pick::Prev).unwrap().0, 30);
        assert_eq!(rec.clip(40, Pick::Next).unwrap().0, 50);
        assert!(rec.clip(9, Pick::At).is_none());
        let (config, since) = rec.since_key().unwrap();
        assert_eq!(config.at_ms, 5);
        assert_eq!(since.iter().map(|p| p.at_ms).collect::<Vec<_>>(), [40, 50]);
    }

    #[test]
    fn pairs_packets_with_their_configuration_within_a_millisecond() {
        let mut rec = VideoRecording::with_budget(1 << 20);
        rec.push_config(config(10));
        rec.push(packet(10, true, 10)).unwrap();
        rec.push(packet(10, false, 10)).unwrap();
        // The screen turns within the same millisecond.
        rec.push_config(VideoConfig {
            width: 1280,
            height: 720,
            ..config(10)
        });
        assert!(
            rec.push(packet(10, false, 10)).is_none(),
            "a delta before the new configuration's key frame"
        );
        let (config, packets) = rec.since_key().unwrap();
        assert_eq!(config.width, 720, "the key frame's own configuration");
        assert_eq!(packets.len(), 2);
        let (_, clip) = rec.clip(10, Pick::At).unwrap();
        assert_eq!(u32::from_le_bytes(clip[17..21].try_into().unwrap()), 720);

        rec.push(packet(10, true, 10)).unwrap();
        let (config, packets) = rec.since_key().unwrap();
        assert_eq!(config.width, 1280);
        assert_eq!(packets.len(), 1);
        assert!(packets[0].at_ms >= config.at_ms);
    }

    #[test]
    fn lets_go_of_whole_groups_of_pictures() {
        let mut rec = VideoRecording::with_budget(45);
        rec.push_config(config(0));
        for (at, key) in [
            (10, true),
            (20, false),
            (30, true),
            (40, false),
            (50, false),
        ] {
            rec.push(packet(at, key, 10));
        }
        let info = rec.info();
        assert_eq!(info.from_ms, Some(30), "the first group went as a whole");
        assert_eq!(info.frames, 3);

        // A new configuration (the screen turned) takes over at its key frame.
        rec.push_config(VideoConfig {
            width: 1280,
            height: 720,
            ..config(60)
        });
        rec.push(packet(70, true, 10));
        rec.push(packet(80, false, 10));
        rec.push(packet(90, true, 10));
        let (_, clip) = rec.clip(95, Pick::At).unwrap();
        assert_eq!(u32::from_le_bytes(clip[17..21].try_into().unwrap()), 1280);
        assert_eq!(
            rec.configs.len(),
            1,
            "the old configuration went with its packets"
        );
    }
}
