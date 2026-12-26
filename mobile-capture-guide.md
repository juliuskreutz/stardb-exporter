# Export achievements from Android, iOS and other devices

How to get your **Honkai: Star Rail**, **Genshin Impact** or **Zenless Zone Zero** achievements into [stardb.gg](https://stardb.gg) when you play on a device that can't run the exporter.

> **Status (December 2026):** these steps come from the source code and documentation of each tool. They have not all been tested on real devices.

If your PC can run the game, you don't need this guide: log in on the PC with the same account and use [stardb-exporter](https://github.com/juliuskreutz/stardb-exporter/releases/latest) normally.

## Two ways to do it

The exporter needs to see the network traffic of the game logging in. You can give it that in two ways:

| | [A. Hotspot](#option-a-hotspot) | [B. Capture file](#option-b-load-a-capture-file) |
|---|---|---|
| **How** | Your device goes online through your computer, and the exporter reads the traffic live | You record the traffic to a file, then load it into the exporter |
| **Devices** | Android, iOS, maybe consoles | Anything you can get a `.pcap` or `.pcapng` from |
| **Computer** | Windows, Mac or Linux, with Wi-Fi | Windows, Mac or Linux |
| **Installed on your device** | Nothing | Depends on how you record |

## Before you start

These rules apply to both options:

1. **Start capturing before you open the game.** The start of the login is needed to decrypt the rest.
2. **Fully close the game first.** Swipe it away in the app switcher. On a console, close it instead of leaving it suspended.
3. **Turn off VPNs on the device you play on**, including ad blockers that work as a VPN. PCAPdroid's own VPN is the exception.
4. **Log in until you can move around** before you stop.

---

## Option A: hotspot

Your computer shares its internet connection over Wi-Fi, and the exporter on it sees the game's traffic pass through.

Being on the same home Wi-Fi is **not** enough. Your device has to be connected to the computer's own hotspot.

### 1. Turn on the hotspot

First turn off any VPN on the computer.

- **Windows:** open **Settings > Network & internet > Mobile hotspot** and turn it on.
- **Mac:** open **System Settings > General > Sharing > Internet Sharing** and share your connection to devices using **Wi-Fi**. The Mac usually needs to get its own internet another way, such as Ethernet.
- **Linux:** turn on the hotspot in your desktop's Wi-Fi settings, or with NetworkManager:

  ```sh
  nmcli device wifi hotspot ssid stardb password CHOOSE_A_PASSWORD
  ```

  Many Wi-Fi adapters can't be a hotspot and stay connected to Wi-Fi at the same time. If yours can't, use Ethernet for the internet connection.

### 2. Start the exporter

Download it from the [latest release](https://github.com/juliuskreutz/stardb-exporter/releases/latest). On Linux, use one **newer than v2.28.0**, since older ones only start on some distributions.

- **Windows:** open `stardb-exporter-pktmon.exe` and accept the administrator prompt.
- **Mac:** run the exporter as root. If macOS blocks it, allow it in **System Settings > Privacy & Security**.

  ```sh
  chmod +x stardb-exporter-macos
  sudo ./stardb-exporter-macos
  ```

- **Linux:** give the exporter permission to capture, then run it:

  ```sh
  chmod +x stardb-exporter-linux
  sudo setcap CAP_NET_RAW=+ep stardb-exporter-linux
  ./stardb-exporter-linux
  ```

### 3. Capture the login

1. On your device, close the game and connect to the hotspot.
2. If the device has mobile data or a network cable, turn it off or unplug it so that the game can't use it instead.
3. In the exporter, pick your game, click **Achievement Exporter** and wait for the **Ready~!** message.
4. On your device, open the game and log in.
5. When the exporter finishes, [import the result](#import-the-result).

**Nothing captured?** On Windows, try `stardb-exporter-pcap.exe` with [Npcap](https://npcap.com/#download), installed with *WinPcap API-compatible mode* ticked. On Mac or Linux, [record the hotspot with tcpdump](#any-device-hotspot-and-tcpdump) instead.

---

## Option B: load a capture file

**Any `.pcap` or `.pcapng` file works, however you made it**, as long as it contains the game's login from the start. It doesn't matter which device or tool it came from.

### Load it into the exporter

1. Open [stardb-exporter](https://github.com/juliuskreutz/stardb-exporter/releases/latest) and pick your game.
2. Click **Load capture**.
3. Select your file, then [import the result](#import-the-result).

`.pcap` files need an exporter **newer than v2.28.0**. Older versions only open `.pcapng`, and have the button under **Debug**.

**Never share a capture file.** It contains your login traffic, and may include traffic from other apps too.

### Ways to make a capture file

If you already have your own way, use that. Otherwise:

| Tool | Device | Computer | File |
|---|---|---|---|
| [PCAPdroid](#android-pcapdroid) | Android, no root | Not needed to record | `.pcap` |
| [pymobiledevice3](#ios-pymobiledevice3) | iOS, no jailbreak | Windows, Mac or Linux | `.pcapng` |
| [rvictl](#ios-rvictl-on-a-mac) | iOS, no jailbreak | Mac | `.pcap` |
| [Hotspot and tcpdump](#any-device-hotspot-and-tcpdump) | Anything that can join the hotspot | Mac or Linux | `.pcap` |
| [Something else](#anything-else) | Any | Depends | Either |

#### Android: PCAPdroid

PCAPdroid records the game's traffic through a VPN that runs only on your phone. Get it from [Google Play](https://play.google.com/store/apps/details?id=com.emanuelef.remote_capture) or [F-Droid](https://f-droid.org/packages/com.emanuelef.remote_capture).

1. Close the game.
2. In PCAPdroid, set the dump mode to **PCAP file** and the app filter to your game.
3. Press start, accept the VPN prompt and choose where to save the file.
4. Open the game and log in until you can move around.
5. Go back to PCAPdroid and press stop.
6. Send the file to your computer and [load it](#load-it-into-the-exporter).

#### iOS: pymobiledevice3

iOS has a built-in capture service that a computer can use over USB, through [pymobiledevice3](https://github.com/doronz88/pymobiledevice3).

**You need:** a USB cable and [Python](https://www.python.org/downloads/) 3.9 or newer. You also need iTunes on Windows or `usbmuxd` on Linux; see the [platform notes](https://doronz88.github.io/pymobiledevice3/installation/#platform-notes).

1. Install the tool. On Mac or Linux, use `python3` instead of `python`:

   ```powershell
   python -m pip install -U pymobiledevice3
   ```

2. Plug in the iPhone, unlock it and tap **Trust** if asked.
3. Check that the computer can see it:

   ```powershell
   python -m pymobiledevice3 usbmux list
   ```

4. Close the game on the phone.
5. Start the capture. Packets will scroll past in the terminal:

   ```powershell
   python -m pymobiledevice3 pcap --out game.pcapng
   ```

6. Open the game and log in until you can move around.
7. Press `Ctrl+C` in the terminal to stop, then [load `game.pcapng`](#load-it-into-the-exporter).

#### iOS: rvictl on a Mac

This uses Apple's own tools. pymobiledevice3 also works on a Mac and is usually simpler.

**You need:** a USB cable and [Xcode](https://developer.apple.com/xcode/).

1. Plug in the iPhone, unlock it and tap **Trust** if asked.
2. In Xcode, open **Window > Devices and Simulators** and copy the phone's identifier (UDID).
3. Create a capture interface, using your own UDID:

   ```sh
   rvictl -s YOUR_UDID
   ```

   It prints the interface name, usually `rvi0`.

4. Close the game, then start the capture:

   ```sh
   sudo tcpdump -i rvi0 -w game.pcap
   ```

5. Open the game and log in until you can move around.
6. Press `Ctrl+C` to stop, then remove the interface:

   ```sh
   rvictl -x YOUR_UDID
   ```

7. [Load `game.pcap`](#load-it-into-the-exporter).

#### Any device: hotspot and tcpdump

This uses the same hotspot as option A, but records to a file instead of running the exporter live.

1. [Turn on the hotspot](#1-turn-on-the-hotspot), then connect your device to it.
2. Find the name of the hotspot's network interface. On a Mac it is usually `bridge100`. On Linux it is usually your Wi-Fi adapter, such as `wlan0`; `ip address` lists them all.
3. Close the game, then start the capture with that name:

   ```sh
   sudo tcpdump -i INTERFACE -w game.pcap "udp portrange 20501-20502 or udp portrange 22101-22102 or udp portrange 23301-23302"
   ```

4. Open the game and log in until you can move around.
5. Press `Ctrl+C` to stop, then [load `game.pcap`](#load-it-into-the-exporter).

#### Anything else

Wireshark, `tcpdump` on your router, or any other tool is fine if the file meets these requirements:

- It is a `.pcap` or `.pcapng` file.
- It starts before the game logs in, and includes traffic in both directions.
- It contains full packets, not just their headers.
- It was recorded as Ethernet or raw IP. Linux "cooked" captures, such as those from `tcpdump -i any`, don't work, so record a specific interface instead.

To keep the file small, you can record only the UDP ports of your game:

| Game | UDP ports |
|---|---|
| Honkai: Star Rail | 23301–23302 |
| Genshin Impact | 22101–22102 |
| Zenless Zone Zero | 20501–20502 |

For example, on a router where `br-lan` is the home network and you play Genshin Impact:

```sh
tcpdump -i br-lan -s 0 -w game.pcap udp portrange 22101-22102
```

---

## Import the result

1. In stardb-exporter, click **Copy … achievements to clipboard**.
2. Paste it at [stardb.gg/import](https://stardb.gg/import).

## Troubleshooting

| Problem | What to do |
|---|---|
| "The exporter started after the game" or "The capture started after the game" | Close the game completely, start capturing, then open the game. |
| No game traffic | Turn off VPNs on the device and check that you picked the right game. For a hotspot, also turn off VPNs on the computer and check that the device is connected to it. |
| "Stopped receiving packets before any achievements" or "The capture ended before any achievements" | You stopped too early. Log in until you can move around. |
| "Couldn't find the key for this game version" | Try once more from the start. If it happens again, the game was probably updated and its new key isn't out yet. Try again later, or load the same capture file again. |
| "Some of the game's packets weren't captured" | Try again with a stronger connection and fewer apps open. |
| "Only .pcapng files can be loaded" | Your exporter is too old to open `.pcap` files. Update it. |
| "Packets skipped because of their link type" | The file isn't Ethernet or raw IP. Record it [another way](#ways-to-make-a-capture-file). |
| ZZZ shows "not received" for Normal or Arcade | Capture again and wait a little longer before stopping. |
