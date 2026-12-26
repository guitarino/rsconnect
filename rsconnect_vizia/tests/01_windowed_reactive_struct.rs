mod common;

fn main() {
    #[cfg(feature = "windowed-tests")]
    if std::env::var_os("RSCONNECT_VIZIA_WINDOWED").is_some() {
        common::run_windowed_main(common::reactive_struct());
        return;
    }
    eprintln!(
        "01_windowed_reactive_struct: skipped (needs RSCONNECT_VIZIA_WINDOWED=1 and --features windowed-tests)"
    );
}
