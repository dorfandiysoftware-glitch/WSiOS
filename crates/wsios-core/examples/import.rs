fn main() {
    let dir = wsios_core::library::default_dir();
    let mut lib = wsios_core::library::Library::load(&dir).unwrap();
    for p in std::env::args().skip(1) {
        println!("{p}: {:?}", lib.import(&dir, std::path::Path::new(&p)).map(|e| e.name));
    }
}
