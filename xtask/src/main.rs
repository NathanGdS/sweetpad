//! Release helpers. Usage: cargo run -p xtask -- <command>

fn main() {
    eprintln!("usage: cargo run -p xtask -- <keygen|sign|manifest|icon>");
    std::process::exit(2);
}
