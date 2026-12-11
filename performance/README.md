# Performance

Implemented host CPU (`/proc/stat`) and RAM (`/proc/meminfo`) snapshots plus
NVIDIA utilization, temperature, and VRAM through `nvidia-smi`. One explicit
benchmark action appends a CSV sample under the user's data directory.

Android game FPS, frame time, frame pacing, and input latency are not measured
yet. Missing values serialize as empty fields and show as unavailable.
