//! Command line for scripts and AI agents, see AGENTS.md.
fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(match opengamebar::cli::run(&arguments) {
        Ok(value) => {
            println!("{value:#}");
            0
        }
        Err(error) => {
            eprintln!("{:#}", serde_json::json!({ "error": error }));
            1
        }
    });
}
