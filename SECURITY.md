# Security

## Report a vulnerability

Please don't describe it in a public issue. If the repository's Security tab has a "Report a vulnerability" button, use that. Otherwise open an issue that only asks for a private contact.

Say which version you run (`vulna --version`), how to reproduce the problem and what someone could do with it. Fixes go into the latest release.

## What to expect from Vulna

Vulna is a development tool and has to be able to read and change your app's traffic. Some of that is by design:

- The control API and the panel have no authentication. They listen on `127.0.0.1` unless you change that, and should stay there. See [the control API's security section](docs/control-api.md#security).
- With body capture or the Device view on, the panel shows headers, cookies, bodies and the device's screen to whoever can open it.
- `--host 0.0.0.0` and `--frontend-host 0.0.0.0` let everyone on your network use the proxy and load your frontend. Use them on networks you trust.

A way around those limits is a vulnerability: for example a web page that reaches the control API from your browser, or a response that runs code in the panel.
