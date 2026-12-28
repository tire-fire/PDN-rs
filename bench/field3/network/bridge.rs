// Device, Ram and the upload mock are extracted from the frozen CLI adapter.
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
    e.d.node.receive(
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
    let ev = d.node.tick(
        t,
        pressed as u8,
        || {
            e.serial += 1;
            e.serial.to_le_bytes()
        },
        |f| emit(i, f.to.as_ptr(), f.data().as_ptr(), f.data().len()),
    );
    if let Some(m) = d.node.completed() {
        let g = &d.node.game;
        d.j.append(
            &mut d.flash,
            &m.pack(Stats {
                wins: g.wins,
                losses: g.losses,
                streak: g.streak,
            }),
        )
        .unwrap();
        d.node.game.records = d.j.count() as u8;
    }
    if d.node.game.state == 20
        && (ev.upload
            || d.retry.is_some_and(|start| t.wrapping_sub(start) > 500) && d.node.game.wifi_ready())
    {
        let done = d.upload(i, online).unwrap();
        d.node.game.upload_response(t, done);
        d.retry = (!done).then_some(t);
    }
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
    e.d.upload(e.index, online).unwrap();
}
#[no_mangle]
extern "C" fn leader(e: &Endpoint) -> u8 {
    e.d.node.links.head()[5]
}
#[no_mangle]
extern "C" fn closed(e: &Endpoint) -> bool {
    e.d.node.links.ring()
}
