fn main() {
    if let Err(e) = bvnc_serve::cli::run(std::env::args().skip(1)) {
        eprintln!("bvnc-serve: {e}");
        std::process::exit(1);
    }
}
