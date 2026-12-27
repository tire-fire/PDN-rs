fn main(){
 println!("cargo:rerun-if-env-changed=PDN_CA_DER");
 let ca=std::env::var("PDN_CA_DER").map(|p|{println!("cargo:rerun-if-changed={p}");std::fs::read(p).expect("DER certificate")}).unwrap_or_default();
 std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("ca.der"),ca).unwrap();
}
