pub fn drop_later<T: Send + 'static>(value: T) {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::sync::{Mutex, OnceLock, mpsc::Sender};
        type Garbage = Box<dyn Send>;
        static TX: OnceLock<Mutex<Sender<Garbage>>> = OnceLock::new();
        let tx = TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Garbage>();
            let _ = std::thread::Builder::new().name("drop-later".into()).spawn(move || for g in rx { drop(g) });
            Mutex::new(tx)
        });
        if let Err(back) = tx.lock().unwrap().send(Box::new(value)) { drop(back.0); }
    }
    #[cfg(target_family = "wasm")]
    drop(value);
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_handed_over_is_freed() {
        let alive = std::sync::Arc::new(());
        let held = alive.clone();
        super::drop_later(vec![held]);
        for _ in 0..200 {
            if std::sync::Arc::strong_count(&alive) == 1 { return }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("not freed");
    }
}
