#[path = "../../../src/bin/device/mod.rs"]
mod device;
use device::{Device, Ram};
use pdn_link::{journal::SIZE, radio::Profile};

struct Endpoint {
    d: Device,
    serial: u128,
    index: usize,
}
extern "C" {
    fn emit(owner: usize, dst: *const u8, data: *const u8, len: usize) -> bool;
    fn hello(owner: usize, data: *const u8);
}
#[no_mangle]
unsafe extern "C" fn create(index: usize, hunter: bool) -> *mut Endpoint {
    let p = Profile {
        number: 10 + index as u16,
        hunter,
    };
    let d = Device::boot(index, p, Ram(vec![255; SIZE as usize])).unwrap();
    Box::into_raw(Box::new(Endpoint {
        d,
        serial: (index as u128) << 64,
        index,
    }))
}
#[no_mangle]
unsafe extern "C" fn destroy(e: *mut Endpoint) {
    drop(Box::from_raw(e))
}
#[no_mangle]
unsafe extern "C" fn deliver(
    e: &mut Endpoint,
    t: u32,
    src: *const u8,
    kind: u8,
    b: *const u8,
    n: usize,
) {
    let mut data = vec![kind];
    if n > 0 {
        data.extend_from_slice(std::slice::from_raw_parts(b, n))
    }
    e.d.receive(
        t,
        std::slice::from_raw_parts(src, 6).try_into().unwrap(),
        &data,
    );
}
#[no_mangle]
unsafe extern "C" fn feed(e: &mut Endpoint, t: u32, j: usize, b: *const u8, n: usize) {
    e.d.node.links.feed(j, t, std::slice::from_raw_parts(b, n))
}
#[no_mangle]
unsafe extern "C" fn tick(e: &mut Endpoint, t: u32, pressed: bool, online: bool) {
    let i = e.index;
    let d = &mut e.d;
    if let Some(bytes) = d.node.links.hello(t) {
        hello(i, bytes.as_ptr())
    }
    d.tick(
        t,
        pressed,
        &mut e.serial,
        online,
        |f| emit(i, f.to.as_ptr(), f.data().as_ptr(), f.data().len()),
        |row| receipt(i, row.id.as_ptr()),
    )
    .unwrap();
}
#[no_mangle]
extern "C" fn value(e: &Endpoint, k: usize) -> i32 {
    e.d.value(
        [
            "state", "wins", "losses", "queued", "links", "boost", "winner", "members",
        ][k],
    )
    .unwrap() as i32
}
#[no_mangle]
extern "C" fn restart(e: &mut Endpoint) {
    let ram = std::mem::replace(&mut e.d.flash, Ram(vec![]));
    e.d = Device::boot(e.index, e.d.p, ram).unwrap()
}
#[no_mangle]
extern "C" fn upload(e: &mut Endpoint, online: bool) {
    e.d.flush(online, |row| unsafe { receipt(e.index, row.id.as_ptr()) })
        .unwrap();
}
#[no_mangle]
extern "C" fn leader(e: &Endpoint) -> u8 {
    e.d.node.links.head()[5]
}
#[no_mangle]
extern "C" fn closed(e: &Endpoint) -> bool {
    e.d.node.links.ring()
}
extern "C" {
    fn receipt(i: usize, p: *const u8);
}
#[no_mangle]
unsafe extern "C" fn queued_id(e: &mut Endpoint, k: usize, out: *mut u8) {
    let r = e.d.j.get(&mut e.d.flash, k).unwrap();
    std::ptr::copy_nonoverlapping(r.as_ptr(), out, 72);
}
