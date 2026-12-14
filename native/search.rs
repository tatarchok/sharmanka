//! Search index kept inside the renderer. Copy UTF-8 once per catalog change.
use std::cell::RefCell;
#[derive(Default)]
struct Index {
    input: Vec<u8>,
    records: Vec<String>,
    matches: Vec<u32>,
}
thread_local! {static INDEX:RefCell<Index>=RefCell::new(Index::default());}
#[unsafe(no_mangle)]
pub fn search_buffer(len: usize) -> *mut u8 {
    INDEX.with_borrow_mut(|index| {
        index.input.resize(len, 0);
        index.input.as_mut_ptr()
    })
}
#[unsafe(no_mangle)]
pub fn build_index() {
    INDEX.with_borrow_mut(|index| {
        index.records = index
            .input
            .split(|b| *b == 0)
            .map(|row| String::from_utf8_lossy(row).to_lowercase())
            .collect();
    });
}
#[unsafe(no_mangle)]
pub fn search(length: usize) -> *const u32 {
    INDEX.with_borrow_mut(|index| {
        let query = String::from_utf8_lossy(&index.input[..length]).to_lowercase();
        index.matches.clear();
        for (i, record) in index.records.iter().enumerate() {
            if record.contains(&query) {
                index.matches.push(i as u32)
            }
        }
        index.matches.as_ptr()
    })
}
#[unsafe(no_mangle)]
pub fn match_count() -> usize {
    INDEX.with_borrow(|i| i.matches.len())
}
#[unsafe(no_mangle)]
pub fn first_row(scroll: f64, count: usize, stride: f64) -> usize {
    let visible = (scroll.max(0.) / stride) as usize;
    (visible / 8 * 8)
        .saturating_sub(8)
        .min(count.saturating_sub(32))
}
