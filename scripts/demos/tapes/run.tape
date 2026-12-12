# vulna run around a command: a scenario plays, the command's own output and
# exit code come through, and an --expect check can fail a passing command.
Output "ci-run.mp4"
Set Shell zsh
Set FontSize 32
Set Width 2480
Set Height 1400
Set Padding 48
Set TypingSpeed 35ms
Set Theme { "background": "#111317", "foreground": "#d7dde5", "cursor": "#5ee6eb", "black": "#1b1e23", "red": "#ff6b4a", "green": "#9be37b", "yellow": "#e6e36b", "blue": "#6bb8ff", "magenta": "#c79bff", "cyan": "#5ee6eb", "white": "#d7dde5", "brightBlack": "#6b7380", "brightRed": "#ff8a6e", "brightGreen": "#b6f09a", "brightYellow": "#f0ee8f", "brightBlue": "#8ccaff", "brightMagenta": "#d7b6ff", "brightCyan": "#8ff0f3", "brightWhite": "#ffffff" }

Hide
Type "cd ${DEMO_WORK} && clear"
Enter
Show
Sleep 600ms
Type "vulna run -q -s deploy -p 19400 --panel-port 19401 --frontend-port 19402 \"
Enter
Type "  --expect 'scenario_fired>=1' -r report.md -r report.json -- bun checkout-check.ts"
Sleep 400ms
Enter
Wait+Screen@60s /wrote report.json/
Sleep 800ms
Type "echo exit $?"
Enter
Wait+Screen@10s /exit 0/
Sleep 1.2s
Type "vulna run -q -s deploy -p 19400 --panel-port 19401 --frontend-port 19402 \"
Enter
Type "  --expect 'failed<=0' -- bun checkout-check.ts"
Sleep 400ms
Enter
Wait+Screen@60s /expected failed<=0/
Sleep 800ms
Type "echo exit $?"
Enter
Wait+Screen@10s /exit 69/
Sleep 2.5s
