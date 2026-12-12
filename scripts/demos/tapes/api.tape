# The control API: add a Mutate rule with a seed, and the same request comes
# back mangled the same way every time.
Output "control-api.mp4"
Set Shell zsh
Set FontSize 32
Set Width 2480
Set Height 1280
Set Padding 48
Set TypingSpeed 28ms
Set Theme { "background": "#111317", "foreground": "#d7dde5", "cursor": "#5ee6eb", "black": "#1b1e23", "red": "#ff6b4a", "green": "#9be37b", "yellow": "#e6e36b", "blue": "#6bb8ff", "magenta": "#c79bff", "cyan": "#5ee6eb", "white": "#d7dde5", "brightBlack": "#6b7380", "brightRed": "#ff8a6e", "brightGreen": "#b6f09a", "brightYellow": "#f0ee8f", "brightBlue": "#8ccaff", "brightMagenta": "#d7b6ff", "brightCyan": "#8ff0f3", "brightWhite": "#ffffff" }

Hide
Type "cd ${DEMO_WORK} && clear"
Enter
Show
Sleep 600ms
Type `curl -s -X PUT localhost:19401/api/arm -H 'content-type: application/json' -d '{"armed":true}' | jq -c '{armed}'`
Enter
Sleep 1.2s
Type `curl -s localhost:19401/api/rules -H 'content-type: application/json' \`
Enter
Type `  -d '{"id":"junk","module":"mutate","path":"/api/products/*","rate":40,"seed":3}' | jq -c`
Enter
Sleep 1.5s
Type `curl -s localhost:19400/api/products/orbit | jq -c '{name, artist, price, stock}'`
Enter
Sleep 1.2s
Type `curl -s localhost:19400/api/products/orbit | jq -c '{name, artist, price, stock}'`
Enter
Sleep 1.5s
Type `curl -s -X PUT localhost:19401/api/arm -H 'content-type: application/json' -d '{"armed":false}' | jq -c '{armed}'`
Enter
Sleep 1s
Type `curl -s localhost:19400/api/products/orbit | jq -c '{name, artist, price, stock}'`
Enter
Wait+Screen@10s /Ana Ferreira/
Sleep 3s
