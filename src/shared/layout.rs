// The original eight MiB board ends its table with nvs_keys. Only that exact
// layout (with optional explicit Rust regions) reserves the remaining tail.
pub const START: u32 = 0x7e1000;
pub const AUX: u32 = START + super::journal::SIZE;
pub const END: u32 = 0x800000;

pub type Partition<'a> = (&'a str, u8, u8, u32, u32, u32);

pub fn supported(
    capacity: usize,
    count: usize,
    matches: impl Fn(usize, Partition<'_>) -> bool,
) -> bool {
    let expected = [
        ("nvs", 1, 2, 0x9000, 0x5000, 0),
        ("otadata", 1, 0, 0xe000, 0x2000, 0),
        ("ota_0", 0, 16, 0x10000, 0x3e0000, 0),
        ("ota_1", 0, 17, 0x3f0000, 0x3e0000, 0),
        ("coredump", 1, 3, 0x7d0000, 0x10000, 0),
        ("nvs_keys", 1, 4, 0x7e0000, 0x1000, 0),
        ("pdnlog", 1, 0x40, START, AUX - START, 0),
        ("pdnaux", 1, 0x41, AUX, END - AUX, 0),
    ];
    capacity >= END as usize
        && (6..=expected.len()).contains(&count)
        && expected[..count]
            .iter()
            .enumerate()
            .all(|(i, &p)| matches(i, p))
}
