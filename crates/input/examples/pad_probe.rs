//! Diagnostico: lista los mandos que ve gilrs y muestra los eventos durante 15 s.
fn main() {
    let mut g = match gilrs::Gilrs::new() {
        Ok(g) => g,
        Err(e) => {
            println!("gilrs no arranca: {e}");
            return;
        }
    };
    for (id, p) in g.gamepads() {
        println!("mando {id}: {} (uuid {:?}, mapping {:?}, conectado {})", p.name(), p.uuid(), p.mapping_source(), p.is_connected());
    }
    let t = std::time::Instant::now();
    while t.elapsed().as_secs() < 15 {
        while let Some(ev) = g.next_event() {
            println!("{:?}", ev);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
