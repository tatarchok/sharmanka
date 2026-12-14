use napi::bindgen_prelude::Buffer;
use napi_derive::napi;

#[napi]
pub fn demux_ts(input: Buffer) -> Buffer {
    if input.first() != Some(&0x47) || input.len() < 188 {
        return input;
    }
    let mut output = Vec::with_capacity(input.len());
    let mut pid = None;
    for packet in input.as_chunks::<188>().0 {
        if packet[0] != 0x47 || packet[3] & 0x10 == 0 {
            continue;
        }
        let channel = u16::from_be_bytes([packet[1] & 31, packet[2]]);
        if !(3..8191).contains(&channel) {
            continue;
        }
        let offset = if packet[3] & 0x20 != 0 {
            5 + packet[4] as usize
        } else {
            4
        };
        let Some(payload) = packet.get(offset..) else {
            continue;
        };
        if packet[1] & 0x40 != 0 {
            if payload.len() < 9
                || payload[..3] != [0, 0, 1]
                || !(0xc0..=0xdf).contains(&payload[3])
            {
                continue;
            }
            pid = Some(channel);
            if let Some(data) = payload.get(9 + payload[8] as usize..) {
                output.extend_from_slice(data);
            }
        } else if pid == Some(channel) {
            output.extend_from_slice(payload)
        }
    }
    if output.is_empty() {
        input
    } else {
        output.into()
    }
}

fn hue(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let span = hi - lo;
    let l = (hi + lo) / 2.;
    if span == 0. {
        return (0., 0., l);
    }
    let h = if hi == r {
        (g - b) / span
    } else if hi == g {
        (b - r) / span + 2.
    } else {
        (r - g) / span + 4.
    };
    (h.rem_euclid(6.) / 6., span / (1. - (2. * l - 1.).abs()), l)
}
#[napi]
pub fn pick_accent(bitmap: Buffer) -> Option<String> {
    let mut buckets = [[0f64; 4]; 24];
    let mut count = 0;
    for px in bitmap.as_chunks::<4>().0 {
        let [b, g, r, _] = std::array::from_fn(|i| px[i] as f64 / 255.);
        let (h, s, l) = hue(r, g, b);
        if s < 0.22 || !(0.12..=0.9).contains(&l) {
            continue;
        }
        count += 1;
        let w = s * s * (1. - (l - 0.5).abs() * 1.4);
        let bkt = &mut buckets[(h * 24.) as usize % 24];
        for (i, v) in [1., r, g, b].iter().enumerate() {
            bkt[i] += v * w;
        }
    }
    if count * 400 < bitmap.len() * 3 {
        return None;
    }
    let score =
        |i: usize| buckets[i][0] + 0.5 * (buckets[(i + 23) % 24][0] + buckets[(i + 1) % 24][0]);
    let idx = (0..24).max_by(|a, b| score(*a).total_cmp(&score(*b)))?;
    let [w, r, g, b] = buckets[idx];
    if w == 0. {
        return None;
    }
    let (h, s, _) = hue(r / w, g / w, b / w);
    let channel = |n: f64| {
        let k = (n + 12. * h) % 12.;
        ((0.62 - 0.38 * s.clamp(0.5, 0.9) * (k - 3.).min(9. - k).clamp(-1., 1.)) * 255.).round()
            as u8
    };
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        channel(0.),
        channel(8.),
        channel(4.)
    ))
}
