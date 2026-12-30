# Build your first iPhone app with XAppStudio

[← XAppStudio](../README.md)

Create **Hello**, a small SwiftUI app, and install it on your iPhone over USB.
Then change the message on the screen and install the update. You’ll use the
terminal only to create the project.

## Before you start

You can create and analyze the project with just [XAppStudio](installation.md)
on Windows or Linux. This tutorial uses the [English interface](installation.md#language).

To build and install the app, you’ll also need the following.

- **An iPhone running iOS 27.0 or later** and a USB data cable. The template
  sets the minimum iOS version to 27.0. On Windows, install Apple Devices if
  your PC doesn’t detect your iPhone. On Linux, start `usbmuxd`.
- **An iPhoneOS 27 SDK** with Swift modules for iPhone. XAppStudio downloads
  the [build tools](installation.md#build-tools) on demand. Obtain the Apple
  SDK separately and check that you have [permission to use it on your PC](projects.md#set-up-iphoneos-27-on-windows).
- **An internet connection and an Apple account** that belongs to a development
  team. A free Personal Team works too.

## 1. Create the project

Choose a working directory that doesn’t already contain a folder named
`Hello`. Replace `com.example.hello` with a unique bundle ID for your app.
Keep the same ID when you update the app.

**Windows** — Open PowerShell in your working directory. If you installed
XAppStudio in a different location, adjust the path on the first line.

```powershell
$xapp = "$env:LOCALAPPDATA\Programs\XAppStudio\dist\xapp-signer.exe"
& $xapp new Hello --bundle-id com.example.hello
```

**Linux** — Open a terminal in the directory that contains the executable
AppImage. On ARM64, replace `x86_64` with `aarch64`.

```sh
./XApp-Signer-linux-x86_64.AppImage --cli new Hello --bundle-id com.example.hello
```

The command prints the path to `Hello/xtool.yml`. XAppStudio reads this
format directly, so you don’t need to install xtool.

## 2. Explore the project

Open the `Hello` folder in your editor. You should see these files.

```text
Hello/
├── .gitignore
├── Info.plist
├── Package.swift
├── Sources/
│   └── Hello/
│       └── Application.swift
└── xtool.yml
```

Open `xtool.yml` and check that `bundleID` matches the ID you chose.
The `product` field identifies the product in `Package.swift` that becomes
your app. The `infoPath` field points to `Info.plist`, which sets the name
that appears below the app icon.

Now open `Sources/Hello/Application.swift`.

```swift
import SwiftUI

@main
struct Application: App {
    var body: some Scene {
        WindowGroup { Text("Hello") }
    }
}
```

`@main` marks the app’s entry point. When you open the app, SwiftUI displays
the text inside `WindowGroup`. Leave the file as it is for your first build.

## 3. Analyze and build the app

1. Open **XAppStudio** and select **Build project**.
2. If the SDK setup dialog opens, select **Choose folder** and open the
   `iPhoneOS.sdk` folder for physical devices. Keep the original Xcode
   directory structure so the compiler can find the Swift modules. Check
   that SwiftUI verification succeeds, then select **Save and continue**.
   On Windows, you can also [set up the SDK from a XIP archive](projects.md#set-up-iphoneos-27-on-windows).
3. Open `Hello/xtool.yml` and select **Analyze**. Look for the `Hello`
   product and resolve any reported blockers. If you selected **Continue
   without SDK**, select **Choose SDK** before building.
4. Select **Build**. When the build finishes, XAppStudio opens a preview
   of the `.ipa` package. Check the app name **Hello** and the bundle ID.

Analysis reads the configuration without running `Package.swift`. During
a build, SwiftPM can run code on your PC. Only build projects and
dependencies you trust.

## 4. Sign and install Hello

1. Connect your iPhone over USB, unlock it and trust your PC when prompted.
   In XAppStudio, press **F5** and select your iPhone.
2. Select the chain icon to open the pairing panel. If your iPhone is
   unpaired, select **Pair** and confirm on your iPhone.
3. On your development device, open **Settings → Privacy & Security →
   Developer Mode**. If the option is missing, select **Show option on iPhone**
   in the pairing panel. Enable Developer Mode, restart your iPhone and
   confirm. Unlock it and press **F5** again on your PC.
4. In the preview, select **Signing method… → Apple ID → Apply**.
   Select **Sign in**. If Apple requests a verification code, enter it
   in the verification field.
5. Select **Sign and install**. Check the app and destination device,
   then confirm. If Apple lists multiple teams, choose one for Hello.

XAppStudio may register your device and App ID with Apple. Keep your
iPhone connected until the progress bar reaches **100%**. That means
your iPhone has confirmed installation.

Tap **Hello** on the Home Screen. If iOS displays an **Untrusted Developer**
alert, open **Settings → General → VPN & Device Management**. Select your
account, trust your developer profile and open the app again. You should
see **Hello** in the center of the screen.

## 5. Edit the app and run it again

Return to `Sources/Hello/Application.swift`. Replace the line
`WindowGroup { Text("Hello") }` with the following block.

```swift
WindowGroup {
    VStack(spacing: 12) {
        Text("Hello, world!")
            .font(.largeTitle)
        Text("My first SwiftUI app")
            .foregroundStyle(.secondary)
    }
}
```

Save the file. Drag the same `xtool.yml` onto the XAppStudio Home screen.
Select **Build**, then **Sign and install**. Use the same team and iPhone.
Open **Hello** again.

You should now see **Hello, world!** in large type with a second line
in a lighter color. The name below the icon is still **Hello** because
you changed the SwiftUI view and left `Info.plist` unchanged.

## Troubleshooting

| Problem | What to check |
| --- | --- |
| Analysis succeeds but the compiler can’t find SwiftUI | Check that the SDK includes [Swift modules for ARM64 iPhones](projects.md#local-tools-for-arm64-iphones). |
| Your iPhone doesn’t appear after you press **F5** | Check the cable, USB service and [pairing with your PC](iphone.md#pair-your-iphone). |
| Apple lists no teams | Check your [developer account registration](signing.md#diagnostics). |
| iOS rejects the installation | Look up the [message from iOS](iphone.md#if-ios-rejects-the-installation) and check the profile and minimum iOS version. |

If you use a **free Personal Team**, your profile expires after seven days.
You can [renew it in XAppStudio](signing.md#personal-team-in-the-gui).

To try an app with a widget, continue with [Daily](projects.md#ios-27-and-xtool-projects).
