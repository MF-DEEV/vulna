# The Playwright helper under vulna run: the shop's "things to find" tests
# attach to the Vulna that vulna run starts, and the run writes its report.
Output "ci-playwright.mp4"
Set Shell zsh
Set FontSize 30
Set Width 2480
Set Height 1440
Set Padding 48
Set TypingSpeed 25ms
Set PlaybackSpeed 1.5
Set Theme { "background": "#111317", "foreground": "#d7dde5", "cursor": "#5ee6eb", "black": "#1b1e23", "red": "#ff6b4a", "green": "#9be37b", "yellow": "#e6e36b", "blue": "#6bb8ff", "magenta": "#c79bff", "cyan": "#5ee6eb", "white": "#d7dde5", "brightBlack": "#6b7380", "brightRed": "#ff8a6e", "brightGreen": "#b6f09a", "brightYellow": "#f0ee8f", "brightBlue": "#8ccaff", "brightMagenta": "#d7b6ff", "brightCyan": "#8ff0f3", "brightWhite": "#ffffff" }

Hide
Type "cd ${REPO}/packages && export SHOP_WEB_PORT=19430 SHOP_API_PORT=19431 && clear"
Enter
Show
Sleep 500ms
Type "vulna run -q -c ../examples/shop/vulna.toml -t http://127.0.0.1:19431 \"
Enter
Type "  --frontend http://127.0.0.1:19430 -p 19420 --panel-port 19421 --frontend-port 19422 \"
Enter
Type "  --expect 'requests>=5' \"
Enter
Type "  -- bunx playwright test -c playwright/e2e/playwright.config.ts --grep 'things to find'"
Sleep 400ms
Enter
Wait+Screen@150s /[0-9]+ (passed|failed)/
Sleep 2s
Type "echo exit $?"
Enter
Sleep 2.5s
