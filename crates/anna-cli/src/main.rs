use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use anna_core::{ExportId, ReviewStore};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();

    if args.len() == 2 && matches!(args[1].as_str(), "--help" | "-h") {
        println!("Usage: anna get <export-id>");

        return ExitCode::SUCCESS;
    }

    let id = if args.len() == 3 && args[1] == "get" {
        ExportId::parse(&args[2])
    } else {
        None
    };

    let Some(id) = id else {
        let _ = writeln!(io::stderr(), "Usage: anna get <export-id>");

        return ExitCode::FAILURE;
    };

    match ReviewStore::standard().and_then(|store| store.get(&id)) {
        Ok(markdown) => {
            let _ = write!(io::stdout(), "{markdown}");

            ExitCode::SUCCESS
        }
        Err(error) => {
            let _ = writeln!(io::stderr(), "anna: {error}");

            ExitCode::FAILURE
        }
    }
}
