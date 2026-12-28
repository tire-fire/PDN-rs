extern "C" {
    fn receipt(i: usize, p: *const u8);
}
#[no_mangle]
unsafe extern "C" fn queued_id(e: &mut Endpoint, k: usize, out: *mut u8) {
    let r = e.d.j.get(&mut e.d.flash, k).unwrap();
    std::ptr::copy_nonoverlapping(r.as_ptr(), out, 72);
}
