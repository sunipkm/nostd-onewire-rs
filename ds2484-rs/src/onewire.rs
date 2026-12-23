use crate::{
    DeviceConfiguration, Ds2484, Ds2484Error, Interact,
    registers::{DeviceStatus, READ_PTR_CMD},
};
use embedded_hal::{
    delay::DelayNs,
    i2c::{I2c, SevenBitAddress},
};
use embedded_onewire::{
    OneWire, OneWireError, OneWireResult, OneWireStatus, consts::ONEWIRE_SKIP_ROM_CMD_OD,
};

pub(crate) const ONEWIRE_RESET_CMD: u8 = 0xb4;
pub(crate) const ONEWIRE_WRITE_BYTE: u8 = 0xa5;
pub(crate) const ONEWIRE_READ_BYTE: u8 = 0x96;
pub(crate) const ONEWIRE_READ_DATA_PTR: u8 = 0xe1;
pub(crate) const ONEWIRE_SINGLE_BIT: u8 = 0x87;
#[cfg(feature = "triplet-read")]
pub(crate) const ONEWIRE_TRIPLET: u8 = 0x78;
/// Direction-byte bit mask for `ONEWIRE_TRIPLET` (`0x78`): per DS2484/DS2482-100
/// datasheet Table 9 ("Bit Allocation in the Direction Byte"), bit 7 (`V`) sets the
/// write-slot value used on a `0`/`0` read discrepancy and bits 6:0 are don't-care.
#[cfg(feature = "triplet-read")]
pub(crate) const TRIPLET_DIR_BIT: u8 = 1 << 7;

impl<I2C: I2c<SevenBitAddress>, D: DelayNs> OneWire for Ds2484<I2C, D> {
    type Status = DeviceStatus;

    type BusError = Ds2484Error<I2C::Error>;

    fn reset(&mut self) -> OneWireResult<Self::Status, Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        self.onewire_wait()?;
        self.i2c
            .write(self.addr, &[ONEWIRE_RESET_CMD])
            .map_err(Ds2484Error::from)?;
        self.onewire_wait().map(|v| {
            if v.short_detect() {
                Err(OneWireError::ShortCircuit)
            } else if !v.presence() {
                Err(OneWireError::NoDevicePresent)
            } else {
                Ok(v)
            }
        })?
    }

    fn write_byte(&mut self, byte: u8) -> OneWireResult<(), Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        self.onewire_wait()?;
        self.i2c
            .write(self.addr, &[ONEWIRE_WRITE_BYTE, byte])
            .map_err(Ds2484Error::from)?;
        Ok(())
    }

    fn read_byte(&mut self) -> OneWireResult<u8, Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        self.onewire_wait()?;
        self.i2c
            .write(self.addr, &[ONEWIRE_READ_BYTE])
            .map_err(Ds2484Error::from)?;
        self.onewire_wait()?;
        let mut val = [0; 1];
        self.i2c
            .write_read(self.addr, &[READ_PTR_CMD, ONEWIRE_READ_DATA_PTR], &mut val)
            .map_err(Ds2484Error::from)?;
        Ok(val[0])
    }

    fn write_bit(&mut self, bit: bool) -> OneWireResult<(), Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        self.onewire_wait()?;
        self.i2c
            .write(
                self.addr,
                &[ONEWIRE_SINGLE_BIT, { if bit { 0x80 } else { 0x0 } }],
            )
            .map_err(Ds2484Error::from)?;
        Ok(())
    }

    fn read_bit(&mut self) -> OneWireResult<bool, Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        self.write_bit(true)?;
        Ok(self.onewire_wait()?.single_bit_result())
    }

    #[cfg(feature = "triplet-read")]
    fn read_triplet(
        &mut self,
        direction: bool,
    ) -> OneWireResult<(bool, bool, bool), Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        // Ensure any prior 1-Wire command (e.g. SEARCH_ROM write_byte) has completed
        // (1WB == 0); issuing 1-Wire Triplet while 1WB == 1 is NACKed and ignored.
        self.onewire_wait()?;
        let dir_byte = if direction { TRIPLET_DIR_BIT } else { 0x00 };
        self.i2c
            .write(self.addr, &[ONEWIRE_TRIPLET, dir_byte])
            .map_err(Ds2484Error::from)?;
        Ok(self.onewire_wait().map(|v| {
            (
                v.single_bit_result(),
                v.triplet_second_bit(),
                v.branch_dir_taken(),
            )
        })?)
    }

    fn get_overdrive_mode(&mut self) -> bool {
        self.overdrive
    }

    fn set_overdrive_mode(&mut self, enable: bool) -> OneWireResult<(), Self::BusError> {
        let mut config = DeviceConfiguration::new();
        config.read(self)?;
        let cur = config.onewire_speed();
        if enable == cur {
            return Ok(()); // No change needed
        }
        if !cur {
            // not currently in overdrive mode
            self.reset()?;
            self.write_byte(ONEWIRE_SKIP_ROM_CMD_OD)?;
            config.set_onewire_speed(true);
            config.write(self)?;
            self.overdrive = true;
            self.reset()?; // reset the bus to apply changes
        } else {
            config.set_onewire_speed(false);
            config.write(self)?;
            self.overdrive = false;
            self.reset()?; // reset the bus to apply changes
        }
        Ok(())
    }

    fn set_strong_pullup(&mut self, enable: bool) -> OneWireResult<(), Self::BusError> {
        if self.reset {
            return Err(OneWireError::BusUninitialized);
        }
        // Read the current DeviceConfiguration (0xc3) first so existing APU / 1WS
        // bits are preserved. `config.write` waits for 1WB == 0 before issuing
        // Write Configuration (0xd2) with the upper-nibble one's complement.
        let mut config = DeviceConfiguration::new();
        config.read(self)?;
        config.set_strong_pullup(enable);
        config.write(self)?;
        Ok(())
    }
}
