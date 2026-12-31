# Use your iPhone over USB

[← XAppStudio](../README.md)

[Pairing and debugging](#usb-pairing-and-debugging) · [Installation problems](#if-ios-rejects-the-installation) · [Files](#browse-iphone-files) · [Screen](#mirror-your-iphone-screen-on-windows-and-linux) · [Syslog](#syslog-and-ios-diagnostics)

## Wi-Fi installation

Pair the iPhone over USB first. Enable Wi-Fi sync in the host device manager. Use a device service that advertises paired network devices through usbmuxd. Connect both devices to the same trusted network. On Home, select **Wi-Fi**, refresh and check the device identifier before installation.

```sh
xapp-signer devices --wifi --show-udid
xapp-signer device --wifi --udid DEVICE_UDID --install Signed.ipa
xapp-signer launch INSTALLED_BUNDLE_ID --wifi --udid DEVICE_UDID
xapp-signer dev Daily/xtool.yml --sdk /path/to/iPhoneOS.sdk --wifi --udid DEVICE_UDID --launch
```

The sign, device, dev, launch and uninstall commands accept `--wifi`. They only consider the selected transport. USB remains the default. If no network device appears, check Wi-Fi sync and the device service. On hosts that expose only USB devices, use a cable. Pairing, debugging panels, file access, screen controls and scheduled renewals require USB. Launch requires developer services on the selected connection.

## USB pairing and debugging

### Launch or uninstall from the CLI

Use `xapp-signer devices --show-udid` to list USB identifiers. Replace the placeholders below. Use the exact installed bundle ID, including any team suffix added during signing. Omit `--udid` to select a connected device.

```sh
xapp-signer launch INSTALLED_BUNDLE_ID --udid DEVICE_UDID
xapp-signer uninstall INSTALLED_BUNDLE_ID --udid DEVICE_UDID
```

Launch requires the same developer services as the debugger. It prints the process ID and leaves an existing process running. **Uninstall deletes the app and its local data immediately.** It checks for a user app with that ID before removal and checks the inventory again afterward.

### Pair your iPhone

1. Connect your iPhone over USB, unlock it and trust the PC only if you know it. Select **Refresh** and choose the device.
2. Select the chain icon, **USB pairing and developer image**. If the device is unpaired, select **Pair** and confirm on the device within 90 seconds.

Pairing requires neither an open IPA nor an Apple ID session. The USB service stores the pairing record. The panel neither copies it to apps nor enables Wi-Fi debugging.

### Debug an app

1. Select the terminal icon and open **App debugging**. Check the iOS version and select the installed app’s identifier. The panel preselects the app if the open IPA has the same identifier. Select **Status** to read the current PID. The panel also shows the icon when SpringBoard supplies it. Close and reopen the terminal window to reload the app list.
2. Select **Start** to open the app. **Stop** ends the selected process. Save app data first. If the PID changes, select **Status** before trying again.
3. You can select **Start logging** even before opening the app on your iPhone. The panel filters syslog messages by executable name. If it knows the PID when logging starts, it also filters by PID. Without a PID, the name must be unique among user apps.
4. Check the status and counter in **USB logs**. Enlarge the window to see more lines and read messages across the available width. Each message shows its source above it, along with the date, time and level when available. Warnings appear in orange and errors in red. The panel keeps the last 200 lines in memory, up to 2,048 characters each.
5. Select **Stop logging** to stop reading or **Clear** to empty the panel. If you restart the app, refresh its status and restart logging. Switching apps or closing the terminal window stops logging and clears the lines.

Process control requires iOS developer services. On iOS 17 and later, XAppStudio uses CoreDevice or Instruments over USB. If neither service is available, the panel requests status from the diagnostics service and disables Start and Stop. Earlier versions use Instruments. Logs may contain personal data.

### Device status

1. Open **Pairing** with the chain icon. The panel displays status automatically, including after a new pairing. XAppStudio checks the USB session, Developer Mode and developer disk image. Select the circular arrow, **Refresh status**, to repeat the checks. A read error leaves the affected service’s status unverified.
2. On iOS 16 and later, check Developer Mode. If the option is missing, select **Show option on iPhone**. Open **Settings → Privacy & Security → Developer Mode**. Enable it only on a development device. Confirm on the phone and check again after restarting.
3. If the image is missing and you need developer services, follow the procedure for your iOS version.
   - Through iOS 16, put `DeveloperDiskImage.dmg` and its signature `DeveloperDiskImage.dmg.signature` in the same directory.
   - For iOS 17 through 26, put `name.dmg` alongside `name.dmg.trustcache` and `BuildManifest.plist` from the same package. If the device does not supply the personalized manifest, idevice may send hardware identifiers to Apple to request it.
   - For iOS 26 and 27, follow the DDI procedure below. Through iOS 25, use **Choose and mount image…** with the extracted Apple files.
4. Keep USB connected. XAppStudio verifies the mount and repeats the checks. To check the running app, follow [Debug an app](#debug-an-app).

#### Xcode developer disk image for iOS 26 and 27

Open **Pairing** and enable Developer Mode.

Select **Start** to authorize preparation and mounting on the selected iPhone. Personalization may send the device’s hardware identifiers to Apple. Keep USB connected. You cannot automatically replace an installed DDI.

1. On iOS 27, XAppStudio reuses the local 27C47 DDI if it passes verification. Otherwise, it searches the build directory used for XIP archives and Downloads for an XIP matching the connected device’s iOS series.
2. If no compatible archive is available, XAppStudio opens the Apple download in your browser. Sign in if necessary and save the file in Downloads. XAppStudio waits up to an hour and resumes automatically. **Cancel extraction** stops preparation before mounting. The browser manages the download separately.
3. XAppStudio verifies the archive and reads `XcodeSystemResources.pkg` without running it. It saves `%USERPROFILE%\.xcode\iOS_DDI-<build>.dmg` and keeps the selected SDK.
4. On iOS 26, XAppStudio mounts the personalized image with the trust cache and manifest. On iOS 27 and later, it installs the Cryptex, which can remain installed after a restart. The panel shows the installed version reported by Cryptex. Separately, it checks whether iOS mounted the DDI at `/System/Developer`. If the DDI is already present, select **Refresh status** to verify it without reinstalling.

On iOS 27 and later, if you see **DDI timed out**, disconnect and reconnect your iPhone over USB. Then select **Refresh status**.

- **Remove DDI from iPhone…** requires separate confirmation for the specified version. Removal may interrupt debugging and CoreDevice capture. The PC copy remains available. If a check fails, select **Refresh status** before taking action.

The catalog uses file sizes and SHA-1 hashes from [Xcode Releases](https://xcodereleases.com/data.json). For 27C47, XAppStudio also checks the known XIP and DDI SHA-256 hashes. For other builds, it calculates the DDI SHA-256 hash during extraction and checks it again on read. These checks do not authenticate the XIP digital signature. Use only Apple archives. Mounting requires a device-compatible manifest and Apple authorization.

### Services, launch options and USB profiles

In the terminal, select **App debugging → Services** to check CoreDevice, if available, and Instruments. The panel also shows the orientation reported by SpringBoard. Select **Back to debugging** to resume app control.

In the terminal’s **App debugging** tab, open **Launch options**. Separate arguments with spaces. Quote values that contain spaces, for example `--title "Two words"`. In the environment field, use `NAME=value OTHER="two words"`. XAppStudio passes the values to the app without running a shell. Never enter secrets. Options remain active until you select **Reset options**, switch apps or close the terminal window.

Under **App debugging**, select **USB profiles** to read installed provisioning profiles. Select a profile and check its App ID, UTC expiration and UUID. **Remove…** requires confirmation. Removal may prevent associated apps from launching. XAppStudio checks the profile again before removal and verifies the result. If a profile is unreadable or the UUID is ambiguous, removal stays disabled.

### If iOS rejects the installation

Read the original iOS message. For more details, open **Syslog** and start logging before trying again. **USB logs** in the debugging panel filters messages for the selected app and may exclude installation service messages.

| Message text | What to check |
| --- | --- |
| `entitlement` | Compare the capabilities requested by the app and each extension with their respective profiles. |
| `provision` | Check the App ID, expiration and UDID. Use **USB profiles** to view installed profiles. |
| `signature`, `verification failed` | Check the certificate and signatures of the app and embedded components. |
| `MinimumOSVersion`, `requires a newer version` | Compare the minimum required version with your iPhone’s iOS version. |
| `not enough space`, `no space left` | Check free space in advanced device details. |
| `invalid package` | Check the IPA structure and the contents of the `Payload` directory. |

## Browse iPhone files

[Pair your iPhone](#pair-your-iphone). Select the **Browse iPhone files** folder icon next to **iPhone mirroring**.

The app tries to open **System** over AFC2. If the connection fails, it opens **Media** over AFC. The first path component identifies the active area. Standard iOS provides only the media area. Neither pairing nor the DDI enables AFC2.

Click a folder to open it. Select a name in the path to return to that folder or select the current folder’s name to refresh it. Scroll horizontally if the path exceeds the bar width. Use Alt+← and Alt+→ to navigate history. Search filters the current folder. Select **←** in the upper-left corner or press Esc to return to Home. Wait for any copy operation to finish first.

Scroll through the results in **List** or the **Preview** grid. Both views hide `.AAE` files. Folder exports include them. **Preview** shows thumbnails of matching JPEG, PNG and HEIC (`.heic` or `.heif`) images. The source file limit is 16 MiB per file. Other items display an icon. You can still open a folder with an image extension even if it shows a thumbnail.

- To copy from your PC, open the destination on your iPhone. Select **Import**, choose **Files…** or **Folders…** and select the items.
- To copy to your PC, check a file or folder, select **Export** and choose the destination folder.

Copies include subfolders. Permissions depend on the iOS service. Use names that are available. If the app encounters a conflict, link or special file, it stops copying. Items already copied remain at the destination.

## Mirror your iPhone screen on Windows and Linux

1. Complete [video and control setup](#set-up-video-and-controls), then select the third icon, **iPhone mirroring**, on the main toolbar. Capture starts immediately.
2. Use the arrows icon to enter full screen or restore the window. **Esc** exits full screen. In windowed mode, select **←** in the upper-left corner or press **Esc** to stop mirroring and return to Home. To view logs while mirroring, open the terminal window first.
3. Select the **camera** to save a PNG screenshot, even during recording. Choose a new name for each file. Avoid capturing confidential data.
4. Select **REC** and choose a new MOV file. The timer shows the recording duration. Select **■ next to the timer** to save the video and continue mirroring. Hover over the check mark to see the path. The video contains only the iPhone screen, without audio. Motion JPEG can use substantial disk space.
5. The square away from the timer stops mirroring and closes the control session. The triangle restarts mirroring. XAppStudio saves the current recording if you exit, stop mirroring or lose the connection. After a disconnect, it tries to reconnect to the same USB device every three seconds. Select **REC** to start a new video.
6. The active transport appears at the top. Hover over the status at the bottom to see capabilities or an error cause. FPS measures frames delivered to the GUI. The time in milliseconds starts when the PC reads pixels after HEVC decoding and ends when the GUI receives them. It excludes monitor display time.

### Set up video and controls

Use an iPhone running iOS 27 or later. [Pair it over USB](#pair-your-iphone), then follow [Device status](#device-status) to enable Developer Mode and install the Apple DDI. Keep Apple USB services running and close apps that use the camera or microphone. The GUI includes the CoreDevice client, video decoder and USB controls. You do not need to install an app on your iPhone.

On every connection, **iPhone mirroring** checks for DisplayService, the installed DDI Cryptex version and mount status. If a check fails, read the message and review setup. Capture leaves the disk image unchanged.

The Rust client in `../xdevice` uses `idevice` for CoreDevice and `rust_h265` to decode HEVC video on the PC. Video and HID share the USB tunnel. The client exchanges frames and commands with the GUI in memory. It opens no HTTP or VNC server and never automatically saves images or typed text.

### HID touch and buttons

- With **HID touch**, click to tap. Hold for a long press. Drag to swipe in a straight line. The client sends the gesture on release. Release inside the image within five seconds.
- To scroll vertically, point to the area of the iPhone screen and turn the mouse wheel. If dragging, release the mouse button first.
- To type, select a field on the iPhone. The HID keyboard uses the US layout for ASCII characters. It also supports arrow keys, Backspace and Enter. The physical keyboard layout configured in iOS may change symbols.
- With Indigo HID, the column to the left of the video contains **Home**, **Lock**, **Volume down**, **Volume up**, **Mute** and **Siri**. Hover over each icon to see its command. The microphone activates Siri. Buttons work even without touch control.
- If Universal HID is missing or fails, video continues without touch or keyboard input. The client discards pending commands. Check the effect of the last command before trying again.

## Syslog and iOS diagnostics

Select a paired USB device. Select the terminal icon on the top toolbar of Home or the pairing panel. A separate window opens for that device. You can keep using the main window. Switch between **Syslog**, **Processes** and **App debugging** without interrupting active logs.

- When the window opens, XAppStudio reads the model, iOS version, Developer Mode status and process list.
- Select **Advanced details** to open the three-column grid. Scroll to see the name, marketing model, hardware, iOS build, CPU architecture, battery, charging status and total, available and used storage. The grid also shows USB and pairing status, app and process counts and the UDID. Hover over a summary or advanced detail entry. Select the adjacent copy icon to copy the full value.
- When you first open the grid, XAppStudio also samples CPU, RAM and uptime through developer services. RAM shows the percentage of pages in use. Uptime may exclude sleep. **N/A** indicates unavailable data. If performance data is missing, check Developer Mode and the developer disk image.
- Select **Hide details** to make more room for logs. In **Syslog** or **Processes**, select **Refresh** to reload device data and processes. If the grid is open, advanced details refresh too. Logging, filters and log history remain active.
- In **Syslog**, select **Start syslog** to read system messages available over USB. Filter by text, process or PID. The counter shows visible messages and the total in memory. **Stop** stops reading. **Clear** removes all messages from memory, including hidden messages. Logging and filters remain active.
- Scroll up to read older messages. The text stays in place as new messages arrive. Return to the bottom to resume automatic scrolling.
- Select one or more levels. **Debug** is purple, **Info** light blue, **Warning** orange and **Error** red. Select a level again to deselect it. **All** resets the level filter and includes messages without a recognized level. Text search remains active.
- **Info** includes Notice. **Warning** includes Warn. **Error** includes Err, Fault, Critical, Alert and Emergency.
- Select **Export…** and choose a new .log or .txt filename. XAppStudio saves the messages matching the filters at the time of the click in UTF-8. It preserves the original text and arrival order. To export all messages in memory, select **All** and clear the search.
- Open **Processes** and search for a name or PID. Switching tabs keeps syslog active.
- Press **Esc** or close the window to stop reading and release the data. The window retains all system messages until you clear them or close the window, up to 2,048 characters per message. Memory use grows during logging. Logs may contain personal data. XAppStudio saves them to disk only on export.
