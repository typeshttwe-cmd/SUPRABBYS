# Graphics validation

The diagnostics backend checks `glxinfo -B`, `vulkaninfo --summary`, and
`nvidia-smi` when those tools are installed. These only probe the host. Track
host driver health, Android renderer identity, API support, and an actual game
workload separately. Host API enumeration does not verify Android acceleration.
