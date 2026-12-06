fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (code, out) = aether_design::dispatch(&args);
    print!("{out}");
    std::process::exit(code);
}
