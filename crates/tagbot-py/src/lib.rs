//! Semántica de Python que el port necesita reproducir bit a bit.
//!
//! - [`Random`]: el Mersenne Twister de `random.Random`, con las mismas secuencias que CPython.
//! - [`float_repr`]: `repr(float)` / `str(float)`.

mod float;
mod random;

pub use float::float_repr;
pub use random::Random;
