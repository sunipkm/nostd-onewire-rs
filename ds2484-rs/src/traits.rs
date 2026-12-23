use crate::{Ds2484, Ds2484Error, variant};
use embedded_hal::{
    delay::DelayNs,
    i2c::{I2c, SevenBitAddress},
};

/// Addresses of registers in the DS2484 / DS2482-100.
pub trait Addressing {
    /// Register address for writing to the bridge.
    const WRITE_ADDR: u8;
    /// Pointer address for reading from the bridge.
    const READ_PTR: u8;
}

/// Trait for interacting with a DS2484 or DS2482-100 I2C 1-Wire master.
///
/// The type parameter `V` selects which chip variant supports the register
/// (defaulting to [`variant::Ds2484`]). Registers supported by both chips
/// implement `Interact<V>` generically for all `V`; DS2484-only registers
/// implement `Interact<variant::Ds2484>` only, and DS2482-100-only registers
/// implement `Interact<variant::Ds2482>` only.
pub trait Interact<V = variant::Ds2484>: Addressing {
    /// Read the register value from the bridge.
    fn read<I: I2c<SevenBitAddress>, D: DelayNs>(
        &mut self,
        dev: &mut Ds2484<I, D, V>,
    ) -> Result<(), Ds2484Error<I::Error>>;
    /// Write the register value to the bridge.
    fn write<I: I2c<SevenBitAddress>, D: DelayNs>(
        &mut self,
        dev: &mut Ds2484<I, D, V>,
    ) -> Result<(), Ds2484Error<I::Error>>;
}
