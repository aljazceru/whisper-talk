pub mod text_injector;

pub use text_injector::{
    apply_word_overrides, is_slow_paste_terminal, paste_keys, wait_released, TextInjector,
};
