#![allow(async_fn_in_trait)]
use crate::{Ds2484, Ds2484Error, traits::Addressing, variant};
use embedded_hal_async::{
    delay::DelayNs,
    i2c::{I2c, SevenBitAddress},
};

/// Trait for interacting with a DS2484 or DS2482-100 I2C 1-Wire master
/// asynchronously.
///
/// The type parameter `V` selects which chip variant supports the register
/// (defaulting to [`variant::Ds2484`]).
pub trait InteractAsync<V = variant::Ds2484>: Addressing {
    /// Read the register value from the bridge asynchronously.
    async fn async_read<I: I2c<SevenBitAddress>, D: DelayNs>(
        &mut self,
        dev: &mut Ds2484<I, D, V>,
    ) -> Result<(), Ds2484Error<I::Error>>;
    /// Write the register value to the bridge asynchronously.
    async fn async_write<I: I2c<SevenBitAddress>, D: DelayNs>(
        &mut self,
        dev: &mut Ds2484<I, D, V>,
    ) -> Result<(), Ds2484Error<I::Error>>;
}
