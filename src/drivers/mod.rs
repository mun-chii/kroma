pub mod aula_f75;
pub mod logitech_g102;

use crate::driver::DeviceDriver;

pub fn create_drivers() -> Vec<Box<dyn DeviceDriver>> {
    vec![
        Box::new(aula_f75::AulaF75Driver::new()),
        Box::new(logitech_g102::LogitechG102Driver::new()),
    ]
}
