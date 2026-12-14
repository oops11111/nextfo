use std::path::Path;
use std::process::ExitCode;

use nextfo_payload_manifest_contract::package_inputs;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    let result = match args.as_slice() {
        [_, command, spec, output] if command == "generate" => {
            package_inputs::generate(Path::new(spec), Path::new(output))
                .map(|()| "package-input bundle generated")
        }
        [_, command, spec, artifact] if command == "verify" => {
            package_inputs::verify(Path::new(spec), Path::new(artifact))
                .map(|()| "package-input bundle verified")
        }
        [_, command, list, root] if command == "verify-tree" => {
            package_inputs::verify_tree(Path::new(list), Path::new(root))
                .map(|()| "expanded tree verified")
        }
        _ => {
            eprintln!("usage: nextfo-package-inputs <generate|verify> <spec> <artifact>");
            eprintln!("       nextfo-package-inputs verify-tree <trusted-list> <expanded-root>");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
