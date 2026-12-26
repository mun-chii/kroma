# Kroma (Rust + GPUI)

Единая кроссплатформенная утилита для управления периферией (Windows / Linux) через плагины устройств. Без тяжёлых фирменных драйверов и Logitech G HUB.

## Поддерживаемые устройства
- **AULA F75** (`258A:010C`) — подсветка, яркость (`0..9`), 3-слойное динамическое превью.
- **Logitech G102 / G203** (`046D:C084`, `046D:C092`, `046D:C09D`) — прямой HID++ 2.0 (RGB, DPI, polling rate).

## Запуск на Linux

1. Установи зависимости для `hidapi` и `gpui`:
   - Debian/Ubuntu: `sudo apt install libhidapi-dev libudev-dev pkg-config`
   - Arch: `sudo pacman -S hidapi systemd-libs pkgconf`
   - Fedora: `sudo dnf install hidapi-devel systemd-devel pkgconf-pkg-config`

2. Добавь udev-правила (`/etc/udev/rules.d/99-kroma.rules`), чтобы не запускать программу от `root`:
   ```udev
   # AULA F75
   KERNEL=="hidraw*", ATTRS{idVendor}=="258a", ATTRS{idProduct}=="010c", MODE="0660", TAG+="uaccess"
   # Logitech G102 / G203
   KERNEL=="hidraw*", ATTRS{idVendor}=="046d", ATTRS{idProduct}=="c084", MODE="0660", TAG+="uaccess"
   KERNEL=="hidraw*", ATTRS{idVendor}=="046d", ATTRS{idProduct}=="c092", MODE="0660", TAG+="uaccess"
   KERNEL=="hidraw*", ATTRS{idVendor}=="046d", ATTRS{idProduct}=="c09d", MODE="0660", TAG+="uaccess"
   ```
   Примени правила:
   ```bash
   sudo udevadm control --reload-rules && sudo udevadm trigger
   ```

3. Запусти:
   ```bash
   cargo run --release
   ```

## Запуск на Windows
Нужен Rust (`stable-x86_64-pc-windows-msvc`) и Visual Studio Build Tools (Desktop development with C++).
```powershell
cargo run --release
```
