use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-env-changed=PDN_CA_DER");
    let ca = env::var("PDN_CA_DER")
        .map(|p| {
            println!("cargo:rerun-if-changed={p}");
            fs::read(p).expect("DER certificate")
        })
        .unwrap_or_default();
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("ca.der"), ca).unwrap();

    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../src");
    let stamp = match env::var("SOURCE_DATE_EPOCH") {
        Ok(s) => jiff::Timestamp::from_second(s.parse().expect("UTC epoch seconds")).unwrap(),
        Err(_) => jiff::Timestamp::now(),
    };
    println!(
        "cargo:rustc-env=PDN_BUILD_DATE={}",
        stamp.strftime("%b %d %Y")
    );
    println!(
        "cargo:rustc-env=PDN_BUILD_TIME={}",
        stamp.strftime("%H:%M:%S")
    );
}
