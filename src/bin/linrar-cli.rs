fn main() {
    std::process::exit(linrar::cli::run(std::env::args().skip(1).collect()));
}
