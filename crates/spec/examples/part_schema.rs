//! Prints the part-file JSON Schema: `cargo run -p apex-spec --example part_schema > kit/part.schema.json`.
fn main() {
    println!(
        "{}",
        serde_json::to_string_pretty(&apex_spec::part_schema()).unwrap()
    );
}
