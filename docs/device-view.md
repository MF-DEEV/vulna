# Device view

The Device tab shows your app next to its traffic: the app's screen on the left, the chart and the request log on the right. Pick a request and its details (the drawer from the Monitor) open next to the screen (under the log, on screens narrower than about 1360 px), so you can see what the app did with a 500 while the request is still in front of you. Esc or Close puts them away.

The screen comes from one of four places, picked above it:

| Source | What it is | Needs |
|---|---|---|
| Frame | your web app in a frame in the panel | `--frontend` |
| Chromium | your web app in a headless Chromium of Vulna's own | `--frontend` and a Chromium |
| Android | a phone or an emulator, mirrored | adb and scrcpy |
| iOS | an iOS Simulator, view-only | a Mac with Xcode |

All but Frame record the screen, so picking a request shows what the app looked like right after it.

## Serving your frontend

Frame and Chromium need your app's frontend, its origin without a path:

```
vulna --target http://localhost:3000 --frontend http://localhost:5173
```

Vulna serves the app on a port of its own, `http://localhost:8070` (`--frontend-port` moves it), and the Device tab shows it from there. Point the app's API calls at the proxy as usual; only those go through the rules. Requests for the frontend itself pass straight through, aren't logged, and never go offline.

Two things follow from the app running on Vulna's port:

- An API that allows only your dev server's origin in CORS has to allow `http://localhost:8070` too.
- Calls the app sends to its own dev server (a Vite `server.proxy`, say) reach the API without passing through Vulna's proxy, so they show up nowhere and nothing breaks them.

`--frontend-host 0.0.0.0` lets another device open the app on that port. Anyone who can reach the port can then load your dev server through it.

### What Vulna changes on the way

- It drops the `X-Frame-Options` header and the `frame-ancestors` directives of the page's `Content-Security-Policy`, keeps the rest of the policy, and adds a policy of its own that allows frames only from the frontend itself and from pages on the panel's port.
- A redirect to the frontend's address (or to another loopback name for it, such as `127.0.0.1` for `localhost`) stays on Vulna's port.
- Pages get one script tag at the start, `/__vulna/frame.js`, which tells the panel where the page is, so the address bar follows the app as it navigates. Under a policy that allows scripts by nonce, the tag carries the page's nonce. A page whose policy rules the script out still works, but the address bar doesn't follow it, and Reload then loads the last address it knew. When a page loads and doesn't report its address (it left your app, or blocks the script), the view says so.
- To make room for the tag, pages are requested uncompressed. Scripts, styles and the app's own `fetch` calls are left alone. WebSockets, such as a dev server's hot reload, pass through.

## Frame

The panel frames the app on its own host name when that reaches it: open the panel at `localhost:8090` and the app loads from `localhost:8070`, at `127.0.0.1:8090` it loads from `127.0.0.1:8070`. Ports don't count towards a site, so the panel and the app are the same site, and cookies the app sets, `SameSite=Strict` ones included, behave as they do when you open the app directly. Browsers don't keep cookies apart by port, so the app also shares them with your dev server on the same host name. Local storage is kept per port, though, so the app at `localhost:8070` doesn't see what it stored at `localhost:5173`.

The frame is sandboxed without top-level navigation, so frame-busting scripts can't take over the panel. A panel opened from another device can't reach a frontend that listens on `127.0.0.1` only; the view says so.

Above the screen you pick a size (Phone 390 × 844, Tablet 820 × 1180, Laptop 1280 × 800, or Fill for the whole area), rotate it, and see how far it is scaled down to fit. The page gets the size you pick as its viewport, so its media queries see a phone. It is still your browser, though, with its user agent, pixel density and mouse. The address bar takes a path on your app (a full URL keeps only its path), Reload loads the page again, and "Open in a tab" opens it outside the panel. The size you pick is remembered in this browser.

## Chromium

Pick Chromium and Vulna runs the app in a headless Chromium of its own, driven over the DevTools protocol, and streams its screen to the panel.

Vulna launches the Chromium you name with `--chromium` (or `[device] chromium`), which has to exist. Otherwise it takes the newest one Playwright downloaded:

```
npx playwright install chromium
```

That puts one in Playwright's cache (`~/Library/Caches/ms-playwright` on macOS, `$XDG_CACHE_HOME/ms-playwright` or `~/.cache/ms-playwright` on Linux, or `PLAYWRIGHT_BROWSERS_PATH`); a full Chromium is preferred over the headless shell. Each start gets a fresh profile in a temporary directory, removed when the browser stops, so your own browser profile is never touched. If Vulna is killed outright (SIGKILL or a crash) while the browser runs, the next Vulna to start stops that leftover browser and removes its profile. A browser another running Vulna owns is left alone.

"Start Chromium" opens the frontend Vulna serves, or a blank page without one. The address bar takes any `http` or `https` address, but only the frontend's port goes through Vulna. Another address loads straight from wherever it lives, while the app's API calls still go wherever the app sends them.

The screen behaves like the device you pick. Phone and Tablet give the page a mobile user agent, a dense screen and touch input, so a click or a drag on the screen reaches the app as a finger. Laptop and Fill are a desktop with a mouse. Clicks, drags, the wheel and the keyboard go to the app while the screen has focus. Tab and ⌘K stay with the panel, so the keyboard can always leave the screen, and the app never sees Tab: reach its fields with the pointer. Alerts, confirms and prompts the page opens are accepted right away, since a dialog would otherwise hold every click.

If the page crashes, the view says so, and Reload brings it back.

## Android

Pick Android to mirror an Android phone or emulator. Vulna does what scrcpy does, without scrcpy's window: it pushes the `scrcpy-server` that comes with scrcpy to the device, reads the screen as H.264, and sends touches and keys back. It needs adb and scrcpy 4 or later. On macOS:

```
brew install scrcpy
brew install --cask android-platform-tools
```

`--adb` and `--scrcpy-server` (or `[device] adb` and `scrcpy_server`) name them. Otherwise Vulna looks for adb in the Android SDK (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, `~/Library/Android/sdk`, `~/Android/Sdk`) and then on `PATH`, and for the server in `SCRCPY_SERVER_PATH`, next to the `scrcpy` on `PATH`, and then in Homebrew's and the usual `share/scrcpy` folders. Vulna has to know the server's version, since the server refuses a client that names another. It reads it from a release file name (`scrcpy-server-v5.0.1`), or else asks the `scrcpy` next to the server, or the one on `PATH`. A phone needs USB debugging on.

The view lists the devices adb sees. Pick one and press Mirror.

- Vulna gives the device the proxy's and the frontend's ports as its own `localhost` (an `adb reverse`), so the app on the device calls `http://localhost:8080` the way it does on your machine. See [Mobile apps](mobile.md).
- With `--frontend`, Mirror opens the app in the device's browser.
- Clicks and drags on the screen are a finger, the wheel scrolls, and keys type into the device. Shortcuts are sent as key presses, and ⌘ counts as Ctrl, so ⌘A selects all as it would on a Mac. Back is the device's Back button.
- Text with accents or emoji goes through the device's clipboard and is pasted, since scrcpy can only type ASCII.
- The address bar opens an address in the device's browser, in the tab it opened before. It doesn't follow the device's own navigation.
- The device keeps its own screen size, so the size buttons are gone here.

Stop (or quitting Vulna, or a mirror that fails to start) stops the server on the device and removes the port forwards and reverses. The server deletes its copy from the device as it starts.

The panel decodes the device's video with the browser's video decoder (WebCodecs), which Chrome, Edge, Safari and Firefox have on a secure page only. Open the panel on `localhost` (or `127.0.0.1`) to watch an Android device, not on a network address.

## iOS Simulator

Pick iOS to show an iOS Simulator. It needs a Mac with Xcode: Vulna uses the `simctl` of the Xcode that `xcode-select` picks (or `DEVELOPER_DIR` names) and macOS's `sips`, so there is nothing else to install. The command line tools alone don't have `simctl`.

The view lists the simulators `simctl` knows, booted ones first. Pick one and press Mirror.

- A simulator that isn't running is booted without its window, and shut down again when you stop it, when Vulna quits, or when the start fails or is cancelled. One that was already running is left running.
- With `--frontend`, Mirror opens the app in the simulator's Safari.
- The simulator shares the Mac's network, so the app on it reaches the proxy and the frontend at `localhost` with no setup.
- The address bar opens an address in Safari, and Reload opens the last one again.

The iOS screen is view-only, since Apple's tools have no way to send a simulator taps or keys. Use the app in the Simulator app (`open -a Simulator` shows the simulator's window) and the panel follows it. Vulna takes screenshots one after another with `simctl io screenshot`, about three a second, shrinks them to 1310 pixels on the longest side (602 × 1310 for an iPhone 17), and records them, so the panel needs no video decoder for them. A change on the screen reaches the recording 0.1 to 0.5 s after it happens, and a screen that lasts less than about a third of a second can fall between two screenshots. Input and live video need a newer idb companion ([#34](https://github.com/MF-DEEV/vulna/issues/34)), and a physical iPhone isn't supported yet ([#26](https://github.com/MF-DEEV/vulna/issues/26)).

## Recording and seeking

Chromium, Android and iOS each record what the device shows, with the time of every frame, and keep the last 128 MiB.

- Chromium records every frame the browser paints, at the page's CSS size and at most about 1.4 million pixels, so a big desktop window records at less than its size. A phone should record at twice its CSS size, for sharper text, but records at 1x for now ([#41](https://github.com/MF-DEEV/vulna/issues/41)).
- Android records the H.264 the device sends, with a key frame every second. Vulna can't decode H.264 itself: a moment of the recording is a short clip from the key frame before it, which the panel decodes.
- iOS records its screenshots as JPEG frames. Each one is timed at the middle of the screenshot call, which is when the screen looked like that.

A chip on the screen says what it shows: LIVE, REPLAY for a moment in the recording (also after the device stops), SCREENSHOTS while the gallery is open, STARTING, FAILED, OFFLINE while the panel is disconnected, or STOPPED. The frame's chip says IN A FRAME, NO APP, OUT OF REACH or OFFLINE. The bar under the screen scrubs through the recording in tenths of a second, steps a frame at a time, and marks each broken request. Pick a request in the log or on the chart and the screen jumps to what the app showed 0.6 s after the response arrived. A picked request also shows that frame in its details, on the Monitor too, as long as the recording covers it. "Live" goes back to the live screen. A request is shown from the recording of the device used last, or from another one when that device recorded nothing at all. The recording stays after the device stops, until Vulna does.

## Screenshots

Switch on "Screenshot when a module fires" (or start with `--screenshots`) and Vulna keeps the screen as it stood 0.6 s after every request a module fired on, at most one a second, up to 300 of them or 64 MiB. "Screenshots" shows them as a gallery of what the user saw at each 500, timeout or mangled response, and picking one shows its request and that moment in the recording. Like body capture, the switch is never saved to `vulna.toml`.

## Security

The recording, the screenshots and the devices are served by the control API, which has no login. Anyone who can reach it can watch the screen, including what is typed into the app, and point the browser at any `http` or `https` address the machine running Vulna can reach. While an Android device is mirrored, they can use the whole device, other apps and notifications included, and while an iOS Simulator is shown they can see its whole screen. Keep the panel on `127.0.0.1` unless you trust the network.
