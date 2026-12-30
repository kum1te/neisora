fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 2 && args[1] == "--version" {
        println!("neisora-update {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.len() != 3 || args[1] != "--job" {
        eprintln!("Use neisora-update --job <local job file>");
        std::process::exit(2);
    }
    let job = std::path::Path::new(&args[2]);
    if neisora_core::updates::install::run(job).is_err() {
        neisora_core::updates::install::report_failure(job);
        std::process::exit(1);
    }
}
