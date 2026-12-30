use flatc_rs_compiler::parser::{Declaration, FbsParser};
use flatc_rs_test_utils::{GoldenTestCase, GoldenTestOptions};
use std::path::PathBuf;

fn transform(input: &str) -> String {
    let parser = FbsParser::new(input);
    match parser.parse() {
        Ok(output) => {
            let mut text = serde_json::to_string_pretty(&output.schema).unwrap();
            for declaration in &output.state.declarations {
                match declaration {
                    Declaration::RootType(root) => {
                        text.push_str(&format!("\n# root_type: {}\n", root.name));
                    }
                    Declaration::Attribute(name) => {
                        text.push_str(&format!("# declared_attribute: {name}\n"));
                    }
                    Declaration::Object(_)
                    | Declaration::Enum(_)
                    | Declaration::Service(_)
                    | Declaration::EndOfInclude => {}
                }
            }
            text
        }
        Err(e) => format!("ERROR: {e}\n"),
    }
}

fn run_single_golden(name: &str) {
    let case = GoldenTestCase {
        name: name.to_string(),
        input_path: PathBuf::from(format!("testdata/parser_golden/{name}.fbs")),
        expected_path: PathBuf::from(format!("testdata/parser_golden/{name}.expected")),
    };
    flatc_rs_test_utils::run_golden_test(&case, &transform, &GoldenTestOptions::from_env())
        .unwrap();
}

include!(concat!(
    env!("OUT_DIR"),
    "/parser_golden_tests_generated.rs"
));
