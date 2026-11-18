//! The handler: maps a request to its response.
//!
//! Every response carries a fixed known value so the wire encoding of each
//! variant can be checked against it. Nothing is stored or computed.

use crate::bus::message::{Request, Response, Status};

pub async fn handle(request: Request) -> Response {
    match request {
        Request::SetBrightness { .. } => Response::SetBrightness(Status::Ok),
        Request::SetCct { .. } => Response::SetCct(Status::Ok),
        Request::GetFwVer => Response::GetFwVer([0x55; 20]),
        Request::GetBrightness => Response::GetBrightness {
            current: 0x1111,
            target: 0x2222,
            remaining_ticks: 0x3333,
        },
        Request::GetCct => Response::GetCct {
            current: 0x4444,
            target: 0x5555,
            remaining_ticks: 0x6666,
        },
        Request::GetTemp => Response::GetTemp(0x7777),
        Request::GetVled => Response::GetVled(0x8888),
        Request::Get2700k => Response::Get2700k(0x9999),
        Request::Get6500k => Response::Get6500k(0xAAAA),
    }
}
