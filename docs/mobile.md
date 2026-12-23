# Mobile apps

A mobile app goes through Vulna the same way a web app does: its API base URL points at Vulna's proxy instead of at the API. What changes is the address, since the app needs one that reaches your computer from where it runs.

| Where the app runs | API base URL | Vulna |
|---|---|---|
| Android emulator | `http://10.0.2.2:8080`, or `http://localhost:8080` with `adb reverse` | as it is |
| Android phone over USB | `http://localhost:8080` with `adb reverse` | as it is |
| iOS Simulator | `http://localhost:8080` | as it is |
| Any phone over Wi-Fi | `http://<your computer's LAN address>:8080` | `--host 0.0.0.0` |

Start Vulna in front of your API as usual:

```
vulna --target http://localhost:3000
```

## Setting the API URL

How the app picks its API URL is up to the app. In an Expo app, a public environment variable does it:

```ts
const API_URL = process.env.EXPO_PUBLIC_API_URL ?? "https://api.example.com";
```

```
EXPO_PUBLIC_API_URL=http://localhost:8080 npx expo start
```

A bare React Native app can use `react-native-config`, a build flavour, or launch arguments. The [Detox helper](test-helpers.md#detox) passes the proxy's address to the app as a launch argument.

## Android

The emulator reaches your computer's `localhost` at `10.0.2.2`, so `http://10.0.2.2:8080` works with Vulna as it is.

`adb reverse` makes a port on your computer the device's own `localhost` port, on an emulator or a phone plugged in over USB:

```
adb reverse tcp:8080 tcp:8080
```

The app then calls `http://localhost:8080`, the same address as on your computer. The [Device view](device-view.md#android) sets this up by itself while it mirrors a device, for the proxy's port and the frontend's, and removes it when it stops.

Apps that target Android 9 (API 28) or later can't use plain HTTP unless they allow it, with `android:usesCleartextTraffic="true"` or a network security config that lists the host. React Native and Expo development builds usually allow it already; a release build usually doesn't.

## iOS Simulator

The simulator shares the Mac's network, so `http://localhost:8080` reaches Vulna with no setup. The [Device view](device-view.md#ios-simulator) can show the simulator's screen next to the traffic.

iOS blocks plain HTTP unless App Transport Security lets it through. `NSAllowsLocalNetworking` set to `true` under `NSAppTransportSecurity` in `Info.plist` allows `localhost` and `.local` host names, and React Native's template sets it. Apple's rules for plain IP addresses have changed between iOS versions, so if requests to a LAN address are blocked, check the ATS settings of your development build first.

## A phone over Wi-Fi

A phone on the same network reaches your computer at its LAN address. Let the proxy listen there:

```
vulna --target http://localhost:3000 --host 0.0.0.0
```

Vulna prints your computer's address on the network under `proxy` when it starts. The phone button in the panel's top bar shows it too, with a QR code. Point the app at that address, such as `http://192.168.1.20:8080`. The upstream (`--target`) can stay on `localhost`, since Vulna calls it from your computer.

- macOS may ask whether `vulna` may accept incoming connections. Allow it, or the phone gets no answer.
- iOS 14 and later ask the user before an app talks to devices on the local network. Accept the prompt on the phone.
- Anyone on the network can reach the proxy while it listens on `0.0.0.0`. The panel and the control API stay on `127.0.0.1` unless you also pass `--panel-host` (or set `[panel] listen`).

For a web app on a phone, also pass `--frontend <your dev server> --frontend-host 0.0.0.0` and scan the QR code the panel shows for the web app, or open the frontend's address by hand (port 8070). The page's API calls need to go to the proxy's network address too. The built-in demo app (`vulna --demo`) does this: it calls the proxy on the host name the page was opened on.

## Next

- [Device view](device-view.md): mirror an Android device or show an iOS Simulator next to its traffic.
- [Test helpers](test-helpers.md#detox): run Detox tests against Vulna.
