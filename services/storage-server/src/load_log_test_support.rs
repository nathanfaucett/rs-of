use std::{cell::RefCell, sync::Once};

thread_local! {
    static LOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Records KV document loads of the calling thread. One logger serves the whole test binary.
struct LoadLog;

impl log::Log for LoadLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("ofdb_kv_store")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LOADS.with_borrow_mut(|loads| loads.push(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

pub fn record_loads() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        log::set_logger(&LoadLog).expect("install the load log");
        log::set_max_level(log::LevelFilter::Trace);
    });
}

pub fn take_loads() -> Vec<String> {
    LOADS.take()
}
