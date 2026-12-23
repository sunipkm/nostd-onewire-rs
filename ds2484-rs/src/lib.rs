#![no_std]
#![deny(missing_docs)]
#![doc = include_str!("../README.md")]

pub use embedded_onewire::{OneWire, OneWireAsync, OneWireError, OneWireResult};
mod error;
mod onewire;
mod onewire_async;
mod registers;
mod registers_async;
mod traits;
mod traits_async;

pub use error::Ds2484Error;
pub use registers::{
    DeviceConfiguration, DeviceStatus, Ds2482Builder, Ds2482Configuration, Ds2484, Ds2484Builder,
    OneWireConfigurationBuilder, OneWirePortConfiguration, variant,
};
pub use traits::Interact;
pub use traits_async::InteractAsync;

/// Results of DS2484-specific function calls.
pub type Ds2484Result<T, E> = Result<T, Ds2484Error<E>>;

/// Type alias for a DS2482-100 I2C-to-1-Wire bridge instance.
///
/// Shares the [`OneWire`], [`OneWireAsync`], and [`DeviceStatus`] interface with
/// [`Ds2484`], while restricting register access at compile time to registers
/// supported by the DS2482-100 ([`Ds2482Configuration`] instead of
/// [`DeviceConfiguration`], and disallowing DS2484-only
/// [`OneWirePortConfiguration`]).
pub type Ds2482<I, D> = Ds2484<I, D, variant::Ds2482>;

/// Error type alias for DS2482-100 operations.
pub type Ds2482Error<E> = Ds2484Error<E>;

/// Result type alias for DS2482-100 operations.
pub type Ds2482Result<T, E> = Ds2484Result<T, E>;

mod test {
    #[cfg(test)]
    extern crate std;

    #[test]
    fn test_ds2484() {
        use crate::registers::{DEVICE_RST_CMD, DEVICE_STATUS_PTR, READ_PTR_CMD};
        extern crate std;
        use super::*;
        use embedded_hal_mock::eh1::delay::NoopDelay as DelayMock;
        use embedded_hal_mock::eh1::i2c::{Mock as I2cMock, Transaction as I2cTransaction};

        let mut i2c = I2cMock::new(&[
            I2cTransaction::write(0x18, std::vec![DEVICE_RST_CMD]), // write the reset command
            I2cTransaction::write_read(
                0x18,
                std::vec![READ_PTR_CMD, DEVICE_RST_CMD],
                std::vec![0x10],
            ), // set the read pointer to the device status and read the status
            I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]), // write the read pointer command
            I2cTransaction::read(0x18, std::vec![DeviceStatus::default().into_bits()]), // read the device status
            I2cTransaction::write(0x18, std::vec![0xd2, 0xf0]), // default configuration
            I2cTransaction::read(0x18, std::vec![0x00]),        // read the configuration
        ]);

        let delay = DelayMock::new();
        let mut ds2484 = Ds2484Builder::default().build(&mut i2c, delay).unwrap();
        let mut stat = DeviceStatus::default();
        stat.write(&mut ds2484).unwrap();
        i2c.done();
    }

    #[cfg(all(test, feature = "triplet-read"))]
    fn make_test_rom(family: u8, serial: [u8; 6]) -> u64 {
        use embedded_onewire::OneWireCrc;
        let mut bytes = [0u8; 8];
        bytes[0] = family;
        bytes[1..7].copy_from_slice(&serial);
        let mut crc = OneWireCrc::default();
        for &b in &bytes[..7] {
            crc.update(b);
        }
        bytes[7] = crc.value();
        u64::from_le_bytes(bytes)
    }

    #[cfg(all(test, feature = "triplet-read"))]
    fn append_triplet_search_txns(
        txns: &mut std::vec::Vec<embedded_hal_mock::eh1::i2c::Transaction>,
        devices: [u64; 2],
    ) {
        use crate::onewire::{
            ONEWIRE_RESET_CMD, ONEWIRE_TRIPLET, ONEWIRE_WRITE_BYTE, TRIPLET_DIR_BIT,
        };
        use crate::registers::{DEVICE_STATUS_PTR, READ_PTR_CMD};
        use embedded_hal_mock::eh1::i2c::Transaction as I2cTransaction;

        const STATUS_PPD: u8 = 1 << 1; // Presence-Pulse Detect
        const STATUS_SBR: u8 = 1 << 5; // Single Bit Result (first triplet read bit)
        const STATUS_TSB: u8 = 1 << 6; // Triplet Second Bit (complement read bit)
        const STATUS_DIR: u8 = 1 << 7; // Branch Direction Taken (third triplet write bit)

        // Simulate two search passes: pass 0 takes 0 at discrepancy (bit index 9),
        // pass 1 takes 1 at that discrepancy.
        let mut prev_rom = 0u64;
        let mut last_discrepancy: u8 = 0;
        for _pass in 0..2 {
            // 1-Wire Reset (0xb4) -> device present (PPD = 1)
            txns.push(I2cTransaction::write(
                0x18,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
            ));
            txns.push(I2cTransaction::read(0x18, std::vec![0x00]));
            txns.push(I2cTransaction::write(0x18, std::vec![ONEWIRE_RESET_CMD]));
            txns.push(I2cTransaction::write(
                0x18,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
            ));
            txns.push(I2cTransaction::read(0x18, std::vec![STATUS_PPD]));

            // Send 1-Wire SEARCH_ROM command (0xf0)
            txns.push(I2cTransaction::write(
                0x18,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
            ));
            txns.push(I2cTransaction::read(0x18, std::vec![STATUS_PPD]));
            txns.push(I2cTransaction::write(
                0x18,
                std::vec![ONEWIRE_WRITE_BYTE, 0xf0],
            ));

            let mut active = [true; 2];
            let mut last_zero = 0u8;
            let mut chosen_rom = 0u64;
            for bit_idx in 0u8..64 {
                let id_bit_num = bit_idx + 1;
                let expected_dir_in = if id_bit_num < last_discrepancy {
                    ((prev_rom >> bit_idx) & 1) != 0
                } else {
                    id_bit_num == last_discrepancy
                };

                // Wired-AND across active slaves for both the ID bit and its complement.
                let mut sbr = true;
                let mut tsb = true;
                for (&dev, &is_active) in devices.iter().zip(active.iter()) {
                    if is_active {
                        let b = ((dev >> bit_idx) & 1) != 0;
                        if !b {
                            sbr = false;
                        }
                        if b {
                            tsb = false;
                        }
                    }
                }
                let dir_taken = match (sbr, tsb) {
                    (false, true) => false,
                    (true, false) => true,
                    (false, false) => {
                        if !expected_dir_in {
                            last_zero = id_bit_num;
                        }
                        expected_dir_in
                    }
                    (true, true) => true,
                };
                if dir_taken {
                    chosen_rom |= 1u64 << bit_idx;
                }
                for (&dev, is_active) in devices.iter().zip(active.iter_mut()) {
                    if *is_active && (((dev >> bit_idx) & 1) != 0) != dir_taken {
                        *is_active = false;
                    }
                }

                let status_byte = STATUS_PPD
                    | (if sbr { STATUS_SBR } else { 0 })
                    | (if tsb { STATUS_TSB } else { 0 })
                    | (if dir_taken { STATUS_DIR } else { 0 });

                txns.push(I2cTransaction::write(
                    0x18,
                    std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                ));
                txns.push(I2cTransaction::read(0x18, std::vec![STATUS_PPD]));
                txns.push(I2cTransaction::write(
                    0x18,
                    std::vec![
                        ONEWIRE_TRIPLET,
                        if expected_dir_in {
                            TRIPLET_DIR_BIT
                        } else {
                            0x00
                        },
                    ],
                ));
                txns.push(I2cTransaction::write(
                    0x18,
                    std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                ));
                txns.push(I2cTransaction::read(0x18, std::vec![status_byte]));
            }
            prev_rom = chosen_rom;
            last_discrepancy = last_zero;
        }
    }

    #[cfg(feature = "triplet-read")]
    #[test]
    fn test_ds2484_triplet_search() {
        use crate::registers::{DEVICE_RST_CMD, DEVICE_STATUS_PTR, READ_PTR_CMD};
        extern crate std;
        use super::*;
        use embedded_hal_mock::eh1::delay::NoopDelay as DelayMock;
        use embedded_hal_mock::eh1::i2c::{Mock as I2cMock, Transaction as I2cTransaction};
        use embedded_onewire::{OneWireSearch, OneWireSearchKind};

        const STATUS_RST: u8 = 1 << 4; // Device Reset

        // Two DS18B20 ROMs that first differ at bit index 9 (`0x01` vs `0x03` in serial[0]).
        let rom1 = make_test_rom(0x28, [0x01, 0x02, 0x03, 0x04, 0x05, 0x06]);
        let rom2 = make_test_rom(0x28, [0x03, 0x02, 0x03, 0x04, 0x05, 0x06]);

        let mut txns = std::vec![
            // Ds2484Builder::build(): device reset + default configuration
            // (0x00 -> 0xf0 with complement).
            I2cTransaction::write(0x18, std::vec![DEVICE_RST_CMD]),
            I2cTransaction::write_read(
                0x18,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                std::vec![STATUS_RST],
            ),
            I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(0x18, std::vec![0x00]),
            I2cTransaction::write(0x18, std::vec![0xd2, 0xf0]),
            I2cTransaction::read(0x18, std::vec![0x00]),
        ];
        append_triplet_search_txns(&mut txns, [rom1, rom2]);

        let mut i2c = I2cMock::new(&txns);
        let delay = DelayMock::new();
        let mut ds2484 = Ds2484Builder::default().build(&mut i2c, delay).unwrap();
        let mut search = OneWireSearch::new(&mut ds2484, OneWireSearchKind::Normal);

        assert_eq!(search.next().unwrap(), Some(rom1));
        assert_eq!(search.next().unwrap(), Some(rom2));
        assert_eq!(search.next().unwrap(), None);
        i2c.done();
    }

    #[test]
    fn test_ds2484_strong_pullup() {
        use crate::registers::{DEVICE_RST_CMD, DEVICE_STATUS_PTR, READ_PTR_CMD};
        use crate::traits::Addressing;
        extern crate std;
        use super::*;
        use embedded_hal_mock::eh1::delay::NoopDelay as DelayMock;
        use embedded_hal_mock::eh1::i2c::{Mock as I2cMock, Transaction as I2cTransaction};

        // Write Configuration (0xd2) requires upper nibble = ~lower_nibble:
        // - 0x00 (all off)        -> (!0x0 << 4) | 0x0 = 0xf0
        // - 0x04 (SPU=1, APU=0)   -> (!0x4 << 4) | 0x4 = 0xb4
        // - 0x01 (SPU=0, APU=1)   -> (!0x1 << 4) | 0x1 = 0xe1
        // When read back from READ_PTR (0xc3), the upper nibble is always 0x0.
        let mut i2c = I2cMock::new(&[
            // Build with default config (0x00 -> writes 0xf0)
            I2cTransaction::write(0x18, std::vec![DEVICE_RST_CMD]),
            I2cTransaction::write_read(
                0x18,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                std::vec![0x10], // Status.RST = 1
            ),
            I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(0x18, std::vec![0x00]),
            I2cTransaction::write(0x18, std::vec![DeviceConfiguration::WRITE_ADDR, 0xf0]),
            I2cTransaction::read(0x18, std::vec![0x00]),
            // set_strong_pullup(true) when current config is 0x00 -> writes 0xb4 (SPU=1)
            I2cTransaction::write_read(
                0x18,
                std::vec![READ_PTR_CMD, DeviceConfiguration::READ_PTR],
                std::vec![0x00],
            ),
            I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(0x18, std::vec![0x00]),
            I2cTransaction::write(0x18, std::vec![DeviceConfiguration::WRITE_ADDR, 0xb4]),
            I2cTransaction::read(0x18, std::vec![0x04]),
            // set_strong_pullup(false) when current config is 0x05 (APU=1 | SPU=1)
            // -> preserves APU=1 and clears SPU=0, writing 0xe1
            I2cTransaction::write_read(
                0x18,
                std::vec![READ_PTR_CMD, DeviceConfiguration::READ_PTR],
                std::vec![0x05],
            ),
            I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(0x18, std::vec![0x00]),
            I2cTransaction::write(0x18, std::vec![DeviceConfiguration::WRITE_ADDR, 0xe1]),
            I2cTransaction::read(0x18, std::vec![0x01]),
        ]);

        let delay = DelayMock::new();
        let mut ds2484 = Ds2484Builder::default().build(&mut i2c, delay).unwrap();
        ds2484.set_strong_pullup(true).unwrap();
        ds2484.set_strong_pullup(false).unwrap();
        i2c.done();
    }

    #[test]
    fn test_ds2484_custom_address() {
        use crate::registers::{DEVICE_RST_CMD, DEVICE_STATUS_PTR, READ_PTR_CMD};
        use crate::traits::Addressing;
        extern crate std;
        use super::*;
        use embedded_hal_mock::eh1::delay::NoopDelay as DelayMock;
        use embedded_hal_mock::eh1::i2c::{Mock as I2cMock, Transaction as I2cTransaction};

        // 0x1b corresponds to DS2482-100 with AD1 = 1, AD0 = 1.
        const CUSTOM_ADDR: u8 = 0x1b;

        let mut i2c = I2cMock::new(&[
            I2cTransaction::write(CUSTOM_ADDR, std::vec![DEVICE_RST_CMD]),
            I2cTransaction::write_read(
                CUSTOM_ADDR,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                std::vec![0x10], // Status.RST = 1
            ),
            I2cTransaction::write(CUSTOM_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(CUSTOM_ADDR, std::vec![0x00]), // Status.1WB = 0
            // Default DeviceConfiguration (0x00) written with upper-nibble complement (0xf0)
            I2cTransaction::write(
                CUSTOM_ADDR,
                std::vec![DeviceConfiguration::WRITE_ADDR, 0xf0],
            ),
            I2cTransaction::read(CUSTOM_ADDR, std::vec![0x00]),
        ]);

        let delay = DelayMock::new();
        let _ds2484 = Ds2484Builder::default()
            .with_address(CUSTOM_ADDR)
            .build(&mut i2c, delay)
            .unwrap();
        i2c.done();
    }

    #[test]
    fn test_config_bit_positions() {
        use super::*;
        // Verify APU (bit 0 = 0x01), PDN (bit 1 = 0x02 on DS2484 only), and
        // SPU (bit 2 = 0x04) stay at their hardware bit positions on both
        // DeviceConfiguration (DS2484) and Ds2482Configuration (DS2482-100).
        let cfg = DeviceConfiguration::new().with_active_pullup(true);
        assert_eq!(cfg.into_bits(), 0x01);

        let cfg = DeviceConfiguration::new().with_power_down_1wire(true);
        assert_eq!(cfg.into_bits(), 0x02);

        let cfg = DeviceConfiguration::new().with_strong_pullup(true);
        assert_eq!(cfg.into_bits(), 0x04);

        let cfg = DeviceConfiguration::new()
            .with_active_pullup(true)
            .with_strong_pullup(true);
        assert_eq!(cfg.into_bits(), 0x05);

        let cfg = Ds2482Configuration::new().with_active_pullup(true);
        assert_eq!(cfg.into_bits(), 0x01);

        let cfg = Ds2482Configuration::new().with_strong_pullup(true);
        assert_eq!(cfg.into_bits(), 0x04);

        let cfg = Ds2482Configuration::new()
            .with_active_pullup(true)
            .with_strong_pullup(true);
        assert_eq!(cfg.into_bits(), 0x05);
    }

    #[test]
    fn test_ds2484_and_ds2482_coexist() {
        use crate::registers::{DEVICE_RST_CMD, DEVICE_STATUS_PTR, READ_PTR_CMD};
        use crate::traits::Addressing;
        extern crate std;
        use super::*;
        use embedded_hal_mock::eh1::delay::NoopDelay as DelayMock;
        use embedded_hal_mock::eh1::i2c::{Mock as I2cMock, Transaction as I2cTransaction};

        const DS2484_ADDR: u8 = 0x18;
        const DS2482_ADDR: u8 = 0x1b;

        let default_port_cfg = OneWirePortConfiguration::default();
        let default_port_readback = std::vec![0x06; 8];

        // DS2484 transactions: reset + config with PDN=0/APU=1 (0x01 -> 0xe1)
        // + write/read OneWirePortConfiguration (0xc3 / 0xb4).
        let mut i2c_2484 = I2cMock::new(&[
            I2cTransaction::write(DS2484_ADDR, std::vec![DEVICE_RST_CMD]),
            I2cTransaction::write_read(
                DS2484_ADDR,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                std::vec![0x10],
            ),
            I2cTransaction::write(DS2484_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(DS2484_ADDR, std::vec![0x00]),
            I2cTransaction::write(
                DS2484_ADDR,
                std::vec![DeviceConfiguration::WRITE_ADDR, 0xe1],
            ),
            I2cTransaction::read(DS2484_ADDR, std::vec![0x01]),
            // OneWirePortConfiguration::write (DS2484-only)
            I2cTransaction::write(DS2484_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(DS2484_ADDR, std::vec![0x00]),
            I2cTransaction::write(DS2484_ADDR, default_port_cfg.to_bytes().to_vec()),
            I2cTransaction::write_read(
                DS2484_ADDR,
                std::vec![READ_PTR_CMD, OneWirePortConfiguration::READ_PTR],
                default_port_readback,
            ),
        ]);

        // DS2482-100 transactions at 0x1b: reset + Ds2482Configuration(APU=1 -> 0xe1)
        // + get_status() + set_strong_pullup(true) masking any spurious bit 1 -> 0xa5.
        let mut i2c_2482 = I2cMock::new(&[
            I2cTransaction::write(DS2482_ADDR, std::vec![DEVICE_RST_CMD]),
            I2cTransaction::write_read(
                DS2482_ADDR,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                std::vec![0x10],
            ),
            I2cTransaction::write(DS2482_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(DS2482_ADDR, std::vec![0x00]),
            I2cTransaction::write(
                DS2482_ADDR,
                std::vec![Ds2482Configuration::WRITE_ADDR, 0xe1],
            ),
            I2cTransaction::read(DS2482_ADDR, std::vec![0x01]),
            // get_status() works on Ds2482 via impl<V> Interact<V> for DeviceStatus
            I2cTransaction::write_read(
                DS2482_ADDR,
                std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                std::vec![0x08],
            ),
            // set_strong_pullup(true): even if readback had bit 1 set (0x03),
            // variant::Ds2482::CONFIG_MASK (0x0d) clears bit 1 before writing
            // APU=1|SPU=1 (0x05 -> complement 0xa5).
            I2cTransaction::write_read(
                DS2482_ADDR,
                std::vec![READ_PTR_CMD, Ds2482Configuration::READ_PTR],
                std::vec![0x03],
            ),
            I2cTransaction::write(DS2482_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
            I2cTransaction::read(DS2482_ADDR, std::vec![0x00]),
            I2cTransaction::write(
                DS2482_ADDR,
                std::vec![Ds2482Configuration::WRITE_ADDR, 0xa5],
            ),
            I2cTransaction::read(DS2482_ADDR, std::vec![0x05]),
        ]);

        // Both chip variants coexist simultaneously in the same scope.
        let mut ds2484: Ds2484<_, _> = Ds2484Builder::default()
            .with_config(DeviceConfiguration::new().with_active_pullup(true))
            .build(&mut i2c_2484, DelayMock::new())
            .unwrap();
        let mut ds2482: Ds2482<_, _> = Ds2482Builder::default()
            .with_address(DS2482_ADDR)
            .with_config(Ds2482Configuration::new().with_active_pullup(true))
            .build(&mut i2c_2482, DelayMock::new())
            .unwrap();

        let mut port_cfg = OneWirePortConfiguration::default();
        port_cfg.write(&mut ds2484).unwrap();
        assert_eq!(port_cfg, OneWirePortConfiguration::default());

        let status = ds2482.get_status().unwrap();
        assert!(status.logic_level());
        ds2482.set_strong_pullup(true).unwrap();

        i2c_2484.done();
        i2c_2482.done();
    }

    #[cfg(test)]
    mod async_tests {
        extern crate std;
        use super::super::*;
        use crate::registers::{DEVICE_RST_CMD, DEVICE_STATUS_PTR, READ_PTR_CMD};
        use crate::traits::Addressing;
        use core::future::Future;
        use core::pin::pin;
        use core::task::{Context, Poll, Waker};
        use embedded_hal::i2c::{ErrorType, I2c as SyncI2c, Operation};
        use embedded_hal_mock::eh1::i2c::{Mock as I2cMock, Transaction as I2cTransaction};

        fn block_on<F: Future>(fut: F) -> F::Output {
            let mut fut = pin!(fut);
            let mut cx = Context::from_waker(Waker::noop());
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(out) => out,
                Poll::Pending => panic!("unexpected Poll::Pending in ready mock future"),
            }
        }

        struct AsyncI2cMock<'a>(&'a mut I2cMock);

        impl ErrorType for AsyncI2cMock<'_> {
            type Error = <I2cMock as ErrorType>::Error;
        }

        impl embedded_hal_async::i2c::I2c for AsyncI2cMock<'_> {
            async fn read(&mut self, address: u8, read: &mut [u8]) -> Result<(), Self::Error> {
                SyncI2c::read(self.0, address, read)
            }

            async fn write(&mut self, address: u8, write: &[u8]) -> Result<(), Self::Error> {
                SyncI2c::write(self.0, address, write)
            }

            async fn write_read(
                &mut self,
                address: u8,
                write: &[u8],
                read: &mut [u8],
            ) -> Result<(), Self::Error> {
                SyncI2c::write_read(self.0, address, write, read)
            }

            async fn transaction(
                &mut self,
                address: u8,
                operations: &mut [Operation<'_>],
            ) -> Result<(), Self::Error> {
                SyncI2c::transaction(self.0, address, operations)
            }
        }

        struct AsyncNoopDelay;

        impl embedded_hal_async::delay::DelayNs for AsyncNoopDelay {
            async fn delay_ns(&mut self, _ns: u32) {}
        }

        #[cfg(feature = "triplet-read")]
        #[test]
        fn test_ds2484_triplet_search_async() {
            use embedded_onewire::{OneWireSearchAsync, OneWireSearchKind};

            const STATUS_RST: u8 = 1 << 4;

            let rom1 = super::make_test_rom(0x28, [0x01, 0x02, 0x03, 0x04, 0x05, 0x06]);
            let rom2 = super::make_test_rom(0x28, [0x03, 0x02, 0x03, 0x04, 0x05, 0x06]);

            let mut txns = std::vec![
                // build_async(): Device Reset + status read + async_write config
                I2cTransaction::write(0x18, std::vec![DEVICE_RST_CMD]),
                I2cTransaction::read(0x18, std::vec![STATUS_RST]),
                I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(0x18, std::vec![0x00]),
                I2cTransaction::write_read(
                    0x18,
                    std::vec![DeviceConfiguration::WRITE_ADDR, 0xf0],
                    std::vec![0x00],
                ),
            ];
            super::append_triplet_search_txns(&mut txns, [rom1, rom2]);

            let mut i2c = I2cMock::new(&txns);
            let mut ds2484 = block_on(
                Ds2484Builder::default().build_async(AsyncI2cMock(&mut i2c), AsyncNoopDelay),
            )
            .unwrap();
            let mut search = OneWireSearchAsync::new(&mut ds2484, OneWireSearchKind::Normal);

            assert_eq!(block_on(search.next()).unwrap(), Some(rom1));
            assert_eq!(block_on(search.next()).unwrap(), Some(rom2));
            assert_eq!(block_on(search.next()).unwrap(), None);
            i2c.done();
        }

        #[test]
        fn test_ds2484_strong_pullup_async() {
            let mut i2c = I2cMock::new(&[
                I2cTransaction::write(0x18, std::vec![DEVICE_RST_CMD]),
                I2cTransaction::read(0x18, std::vec![0x10]),
                I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(0x18, std::vec![0x00]),
                I2cTransaction::write_read(
                    0x18,
                    std::vec![DeviceConfiguration::WRITE_ADDR, 0xf0],
                    std::vec![0x00],
                ),
                // set_strong_pullup(true): 0x00 -> writes 0xb4 (SPU=1)
                I2cTransaction::write_read(
                    0x18,
                    std::vec![READ_PTR_CMD, DeviceConfiguration::READ_PTR],
                    std::vec![0x00],
                ),
                I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(0x18, std::vec![0x00]),
                I2cTransaction::write_read(
                    0x18,
                    std::vec![DeviceConfiguration::WRITE_ADDR, 0xb4],
                    std::vec![0x04],
                ),
                // set_strong_pullup(false): 0x05 (APU|SPU) -> writes 0xe1 (APU)
                I2cTransaction::write_read(
                    0x18,
                    std::vec![READ_PTR_CMD, DeviceConfiguration::READ_PTR],
                    std::vec![0x05],
                ),
                I2cTransaction::write(0x18, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(0x18, std::vec![0x00]),
                I2cTransaction::write_read(
                    0x18,
                    std::vec![DeviceConfiguration::WRITE_ADDR, 0xe1],
                    std::vec![0x01],
                ),
            ]);

            let mut ds2484 = block_on(
                Ds2484Builder::default().build_async(AsyncI2cMock(&mut i2c), AsyncNoopDelay),
            )
            .unwrap();
            block_on(OneWireAsync::set_strong_pullup(&mut ds2484, true)).unwrap();
            block_on(OneWireAsync::set_strong_pullup(&mut ds2484, false)).unwrap();
            i2c.done();
        }

        #[test]
        fn test_ds2484_custom_address_async() {
            const CUSTOM_ADDR: u8 = 0x1b;
            let mut i2c = I2cMock::new(&[
                I2cTransaction::write(CUSTOM_ADDR, std::vec![DEVICE_RST_CMD]),
                I2cTransaction::read(CUSTOM_ADDR, std::vec![0x10]),
                I2cTransaction::write(CUSTOM_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(CUSTOM_ADDR, std::vec![0x00]),
                I2cTransaction::write_read(
                    CUSTOM_ADDR,
                    std::vec![DeviceConfiguration::WRITE_ADDR, 0xf0],
                    std::vec![0x00],
                ),
            ]);

            let _ds2484 = block_on(
                Ds2484Builder::default()
                    .with_address(CUSTOM_ADDR)
                    .build_async(AsyncI2cMock(&mut i2c), AsyncNoopDelay),
            )
            .unwrap();
            i2c.done();
        }

        #[test]
        fn test_ds2482_async() {
            const DS2482_ADDR: u8 = 0x1b;
            let mut i2c = I2cMock::new(&[
                I2cTransaction::write(DS2482_ADDR, std::vec![DEVICE_RST_CMD]),
                I2cTransaction::read(DS2482_ADDR, std::vec![0x10]),
                I2cTransaction::write(DS2482_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(DS2482_ADDR, std::vec![0x00]),
                I2cTransaction::write_read(
                    DS2482_ADDR,
                    std::vec![Ds2482Configuration::WRITE_ADDR, 0xe1],
                    std::vec![0x01],
                ),
                // get_status_async()
                I2cTransaction::write_read(
                    DS2482_ADDR,
                    std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR],
                    std::vec![0x08],
                ),
                // async set_strong_pullup(true) masks bit 1 (0x03 -> 0x05 / 0xa5)
                I2cTransaction::write_read(
                    DS2482_ADDR,
                    std::vec![READ_PTR_CMD, Ds2482Configuration::READ_PTR],
                    std::vec![0x03],
                ),
                I2cTransaction::write(DS2482_ADDR, std::vec![READ_PTR_CMD, DEVICE_STATUS_PTR]),
                I2cTransaction::read(DS2482_ADDR, std::vec![0x00]),
                I2cTransaction::write_read(
                    DS2482_ADDR,
                    std::vec![Ds2482Configuration::WRITE_ADDR, 0xa5],
                    std::vec![0x05],
                ),
            ]);

            let mut ds2482: Ds2482<_, _> = block_on(
                Ds2482Builder::default()
                    .with_address(DS2482_ADDR)
                    .with_config(Ds2482Configuration::new().with_active_pullup(true))
                    .build_async(AsyncI2cMock(&mut i2c), AsyncNoopDelay),
            )
            .unwrap();
            let status = block_on(ds2482.get_status_async()).unwrap();
            assert!(status.logic_level());
            block_on(OneWireAsync::set_strong_pullup(&mut ds2482, true)).unwrap();
            i2c.done();
        }
    }
}
