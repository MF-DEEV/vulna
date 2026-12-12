# The request log as HAR and the session report, straight from the control
# API of a Vulna that is breaking the shop's traffic.
Output "export.mp4"
Set Shell zsh
Set FontSize 32
Set Width 2480
Set Height 1400
Set Padding 48
Set TypingSpeed 30ms
Set Theme { "background": "#111317", "foreground": "#d7dde5", "cursor": "#5ee6eb", "black": "#1b1e23", "red": "#ff6b4a", "green": "#9be37b", "yellow": "#e6e36b", "blue": "#6bb8ff", "magenta": "#c79bff", "cyan": "#5ee6eb", "white": "#d7dde5", "brightBlack": "#6b7380", "brightRed": "#ff8a6e", "brightGreen": "#b6f09a", "brightYellow": "#f0ee8f", "brightBlue": "#8ccaff", "brightMagenta": "#d7b6ff", "brightCyan": "#8ff0f3", "brightWhite": "#ffffff" }

Hide
Type "cd ${DEMO_WORK} && clear"
Enter
Show
Sleep 600ms
Type "curl -s -o run.har localhost:19401/api/har && jq '.log.entries | length' run.har"
Enter
Sleep 1.5s
Type `jq -c '.log.entries[] | select(._vulna.applied != []) | {url: .request.url, status: .response.status,`
Type ` rules: [._vulna.applied[] | "\(.rule_id) \(.tag)"]}' run.har | head -8`
Enter
Sleep 4s
Type "clear && curl -s 'localhost:19401/api/report?format=markdown' | head -24"
Enter
Wait+Screen@10s /Vulna report/
Sleep 4s
