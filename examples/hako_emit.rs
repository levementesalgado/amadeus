//! Emite o plano Hako de uma atenção de 2 cabeças + FFN.
//!
//! `cargo run --release --example hako_emit > kernel.hako`
//! `hako kernel.hako --check`

use amadeus::hako::HakoModule;

fn main() {
    let mut m = HakoModule::new("amadeus_aten");
    m.lower_attention(2);
    m.lower_ffn();
    print!("{}", m.emit());
}
