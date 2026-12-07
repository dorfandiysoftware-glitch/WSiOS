fn main() {
    for p in std::env::args().skip(1) {
        match wsios_core::ipa::read(std::fs::File::open(&p).unwrap()) {
            Ok(i) => println!("{p}: {} ({}) v{} {:?} icon={} -> {:?}", i.name, i.bundle_id, i.version, i.slices, i.icon.is_some(), i.compat),
            Err(e) => println!("{p}: error {e}"),
        }
    }
}
