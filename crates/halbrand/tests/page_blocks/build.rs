//! Takes the Rust code out of the pages, wherever the line above it says `<!-- run -->`.

use std::path::Path;
use std::{env, fs};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let docs = root.join("docs");
    println!("cargo::rerun-if-changed={}", docs.display());
    let mut pages = vec![root.join("README.md")];
    pages.extend(fs::read_dir(docs).unwrap().map(|file| file.unwrap().path()));
    pages.retain(|page| page.extension().is_some_and(|name| name == "md"));
    pages.sort();

    let mut modules = String::new();
    let mut list = String::new();
    let mut count = 0;
    for page in pages {
        println!("cargo::rerun-if-changed={}", page.display());
        let text = fs::read_to_string(&page).unwrap().replace("\r\n", "\n");
        for rest in text.split("\n<!-- run -->\n```rust\n").skip(1) {
            let code = rest.split_once("\n```").expect("the end of the block").0;
            // As in the documentation of Rust, short code can go without `main`.
            let whole = match code.contains("fn main()") {
                true => code.to_owned(),
                false => format!(
                    "fn main() -> Result<(), Box<dyn std::error::Error>> {{\n{code}\nOk(())\n}}"
                ),
            };
            let name = page.file_name().unwrap().to_string_lossy();
            modules += &format!(
                "mod block_{count} {{\n// {name}\n{whole}\n\
                 pub fn run() -> std::process::ExitCode {{\n\
                 std::process::Termination::report(main())\n}}\n}}\n"
            );
            list += &format!("({code:?}, block_{count}::run),\n");
            count += 1;
        }
    }
    let blocks = format!(
        "{modules}\n/// Each block, with a function that runs it.\n\
         pub const BLOCKS: [(&str, fn() -> std::process::ExitCode); {count}] = [\n{list}];\n"
    );
    let out = env::var_os("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join("blocks.rs"), blocks).unwrap();
}
