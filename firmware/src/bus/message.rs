//! The bus's messages: requests and responses, and their wire encoding.

use bin_proto::{BitDecode, BitEncode};
use crate::error::Error;

#[derive(BitDecode, BitEncode, PartialEq, Debug)]
#[bin_proto(discriminant_type = u8)]
pub enum Request {
    #[bin_proto(discriminant = 0x01)]
    SetBrightness { target: u16, ticks: u16 },
    #[bin_proto(discriminant = 0x02)]
    SetCct { target: u16, ticks: u16 },
    #[bin_proto(discriminant = 0x03)]
    SetCal6500k { base: u16, range: u16 },
    #[bin_proto(discriminant = 0x04)]
    SetCal2700k { base: u16, range: u16 },
    #[bin_proto(discriminant = 0x10)]
    GetFwVer,
    #[bin_proto(discriminant = 0x11)]
    GetBrightness,
    #[bin_proto(discriminant = 0x12)]
    GetCct,
    #[bin_proto(discriminant = 0x13)]
    GetTemp,
    #[bin_proto(discriminant = 0x14)]
    GetVled,
    #[bin_proto(discriminant = 0x15)]
    Get2700k,
    #[bin_proto(discriminant = 0x16)]
    Get6500k,
}

#[derive(BitDecode, BitEncode, PartialEq, Debug)]
#[bin_proto(discriminant_type = u8)]
pub enum Status {
    Ok = 0,
    CctOutOfRange = 1,
}

impl<T> From<Result<T, Error>> for Status {
    fn from(result: Result<T, Error>) -> Self {
        match result {
            Ok(_) => Status::Ok,
            Err(Error::CctOutOfRange) => Status::CctOutOfRange,
        }
    }
}

#[derive(BitDecode, BitEncode, PartialEq, Debug)]
#[bin_proto(discriminant_type = u8)]
pub enum Response {
    #[bin_proto(discriminant = 0x81)]
    SetBrightness(Status),
    #[bin_proto(discriminant = 0x82)]
    SetCct(Status),
    #[bin_proto(discriminant = 0x83)]
    SetCal6500k(Status),
    #[bin_proto(discriminant = 0x84)]
    SetCal2700k(Status),
    #[bin_proto(discriminant = 0x90)]
    GetFwVer([u8; 20]),
    #[bin_proto(discriminant = 0x91)]
    GetBrightness {
        current: u16,
        target: u16,
        remaining_ticks: u16,
    },
    #[bin_proto(discriminant = 0x92)]
    GetCct {
        current: u16,
        target: u16,
        remaining_ticks: u16,
    },
    #[bin_proto(discriminant = 0x93)]
    GetTemp(u16),
    #[bin_proto(discriminant = 0x94)]
    GetVled(u16),
    #[bin_proto(discriminant = 0x95)]
    Get2700k(u16),
    #[bin_proto(discriminant = 0x96)]
    Get6500k(u16),
}

#[cfg(test)]
mod tests {
    use super::*;
    use bin_proto::{BitDecodeExt, BitEncodeExt};

    #[test]
    fn request_golden() {
        assert_eq!(
            Request::decode_bytes::<bin_proto::LittleEndian>(&[0x01, 0x34, 0x12, 0x00, 0x01])
                .ok()
                .map(|(v, _)| v),
            Some(Request::SetBrightness {
                target: 0x1234,
                ticks: 0x0100
            })
        );
        assert_eq!(
            Request::decode_bytes::<bin_proto::LittleEndian>(&[0x03, 0x5A, 0x00, 0xB6, 0x26])
                .ok()
                .map(|(v, _)| v),
            Some(Request::SetCal6500k {
                base: 90,
                range: 9910
            })
        );
        assert_eq!(
            Request::decode_bytes::<bin_proto::LittleEndian>(&[0x13])
                .ok()
                .map(|(v, _)| v),
            Some(Request::GetTemp)
        );
        assert!(Request::decode_bytes::<bin_proto::LittleEndian>(&[]).is_err());
        assert!(Request::decode_bytes::<bin_proto::LittleEndian>(&[0x99]).is_err());
    }

    #[test]
    fn response_golden() {
        let mut buf = [0u8; 24];

        let n = Response::GetTemp(0x1234)
            .encode_bytes_buf::<bin_proto::LittleEndian>(&mut buf)
            .unwrap() as usize;
        assert_eq!(&buf[..n], &[0x93, 0x34, 0x12]);

        let n = Response::SetBrightness(Status::Ok)
            .encode_bytes_buf::<bin_proto::LittleEndian>(&mut buf)
            .unwrap() as usize;
        assert_eq!(&buf[..n], &[0x81, 0x00]);


        let n = Response::SetCal6500k(Status::Ok)
            .encode_bytes_buf::<bin_proto::LittleEndian>(&mut buf)
            .unwrap() as usize;
        assert_eq!(&buf[..n], &[0x83, 0x00]);
        let hash = [0x55; 20];
        let n = Response::GetFwVer(hash)
            .encode_bytes_buf::<bin_proto::LittleEndian>(&mut buf)
            .unwrap() as usize;
        let mut exp = vec![0x90u8];
        exp.extend(hash);
        assert_eq!(n, 21);
        assert_eq!(&buf[..21], &exp[..]);

        let n = Response::GetBrightness {
            current: 0x1111,
            target: 0x2222,
            remaining_ticks: 0x3333,
        }
        .encode_bytes_buf::<bin_proto::LittleEndian>(&mut buf)
        .unwrap() as usize;
        assert_eq!(&buf[..n], &[0x91, 0x11, 0x11, 0x22, 0x22, 0x33, 0x33]);
    }
}
