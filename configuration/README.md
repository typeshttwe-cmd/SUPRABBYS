# Configuration

Standoff 2 profiles are stored outside the source tree under
`$XDG_CONFIG_HOME/suprabbys/profiles/` or `~/.config/suprabbys/profiles/`.
The validated key/value `.profile` format holds resolution, DPI, fullscreen,
stretched, FPS cap, and mouse sensitivity. Applying a profile only sends
Android `wm size` and `wm density`; the remaining fields are persistence-only.
Keymaps and general settings are not implemented.
