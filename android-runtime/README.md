# Android runtime adapters

The current adapter delegates status, session start/stop, app listing, and log
access to system Waydroid commands. ADB handles device discovery, Android build
properties, display profile application, and APK install. Instance management,
image lifecycle, and system package setup are not implemented. The app never
installs or replaces runtime packages implicitly.
