mod common;

fn main() {
    #[cfg(feature = "windowed-tests")]
    if std::env::var_os("RSCONNECT_VIZIA_WINDOWED").is_some() {
        common::run_windowed_main(common::scope_dispose());
        return;
    }
    eprintln!(
        "03_windowed_scope_dispose: skipped (needs RSCONNECT_VIZIA_WINDOWED=1 and --features windowed-tests)"
    );
}
