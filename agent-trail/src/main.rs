fn main() {
    let argv: Vec<String> = std::env::args().collect();
    std::process::exit(agent_trail::cli::run(&argv));
}
