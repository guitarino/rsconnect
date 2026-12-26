mod common;

fn main() {
    #[cfg(feature = "windowed-tests")]
    if std::env::var_os("RSCONNECT_VIZIA_WINDOWED").is_some() {
        common::run_windowed_main(common::counter_untracked());
        return;
    }
    eprintln!(
        "00_windowed_counter_untracked: skipped (needs RSCONNECT_VIZIA_WINDOWED=1 and --features windowed-tests)"
    );
}
