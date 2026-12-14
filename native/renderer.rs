//! Rust compiled to WebAssembly, shared by the queue and visualization adapters.
use std::cell::RefCell;

#[unsafe(no_mangle)]
pub fn next_repeat(mode: i32) -> i32 {
    (mode + 1).rem_euclid(3)
}

// -1 leaves playback alone. -2 restarts the current HTMLMediaElement.
#[unsafe(no_mangle)]
pub fn advance(len: i32, current: i32, direction: i32, repeat: i32, position: f64) -> i32 {
    if len <= 0 {
        return -1;
    }
    if direction == 0 && repeat == 2 {
        return -2;
    }
    if direction < 0 && position > 3. {
        return -2;
    }
    let target = if direction < 0 {
        current - 1
    } else {
        current + 1
    };
    if (0..len).contains(&target) {
        target
    } else if repeat == 1 {
        target.rem_euclid(len)
    } else if direction < 0 {
        0
    } else {
        -1
    }
}

#[unsafe(no_mangle)]
pub fn after_move(active: i32, from: i32, to: i32) -> i32 {
    if active == from {
        to
    } else if from < active && to >= active {
        active - 1
    } else if from > active && to <= active {
        active + 1
    } else {
        active
    }
}
#[unsafe(no_mangle)]
pub fn after_remove(len: i32, active: i32, removed: i32, repeat: i32) -> i32 {
    if len <= 1 {
        return -1;
    }
    if removed < active {
        return active - 1;
    }
    if removed == active && removed == len - 1 {
        return if repeat == 1 { 0 } else { len - 2 };
    }
    active
}
thread_local! {
    static ORDER:RefCell<Vec<u32>>=const{RefCell::new(Vec::new())};
    static LEVELS:RefCell<Spectrum>=RefCell::new(Spectrum::default());
}
#[unsafe(no_mangle)]
pub fn shuffle(len: u32, seed: u32) -> *const u32 {
    ORDER.with_borrow_mut(|v| {
        v.clear();
        v.extend(0..len);
        let mut x = seed.max(1);
        for i in (1..v.len()).rev() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let j = ((x as u64 * (i + 1) as u64) >> 32) as usize;
            v.swap(i, j);
        }
        v.as_ptr()
    })
}

struct Spectrum {
    input: [u8; 512],
    bands: [f32; 21],
    average: f32,
    last_beat: f64,
    ranges: [(usize, usize); 16],
    rate: f32,
}
impl Default for Spectrum {
    fn default() -> Self {
        Self {
            input: [0; 512],
            bands: [0.; 21],
            average: 0.,
            last_beat: 0.,
            ranges: [(0, 0); 16],
            rate: 0.,
        }
    }
}
#[unsafe(no_mangle)]
pub fn spectrum_input() -> *mut u8 {
    LEVELS.with_borrow_mut(|v| v.input.as_mut_ptr())
}
#[unsafe(no_mangle)]
pub fn spectrum_output() -> *const f32 {
    LEVELS.with_borrow(|v| v.bands.as_ptr())
}
#[unsafe(no_mangle)]
pub fn analyze(rate: f32, sensitivity: f32, now: f64) -> bool {
    LEVELS.with_borrow_mut(|v| {
        if rate > 0. && rate != v.rate {
            v.rate = rate;
            let bin = |i: usize| 30. * (16000f32 / 30.).powf(i as f32 / 16.) * 1024. / rate;
            for (i, pair) in v.ranges.iter_mut().enumerate() {
                let lower = (bin(i).floor() as usize).min(511);
                *pair = (lower, (bin(i + 1).ceil() as usize).clamp(lower + 1, 512));
            }
        }
        for i in 0..16 {
            let raw = if rate > 0. {
                let (lo, hi) = v.ranges[i];
                *v.input[lo..hi].iter().max().unwrap_or(&0)
            } else {
                v.input[i]
            };
            let target = (raw as f32 * sensitivity / 255.).min(1.);
            let old = v.bands[i];
            v.bands[i] = old + (target - old) * if target > old { 0.55 } else { 0.12 };
        }
        for (i, (start, n)) in [(0, 3), (4, 6), (10, 6), (0, 16)].into_iter().enumerate() {
            v.bands[16 + i] = v.bands[start..start + n].iter().sum::<f32>() / n as f32;
        }
        let bass = v.bands[16];
        let beat = bass > v.average * 1.25 + 0.06 && bass > 0.3 && now - v.last_beat > 240.;
        if beat {
            v.last_beat = now;
            v.bands[20] = 1.;
        }
        v.bands[20] *= 0.9;
        v.average = v.average * 0.94 + bass * 0.06;
        beat
    })
}
mod search;
