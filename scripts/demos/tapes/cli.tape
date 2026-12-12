# The banner and the request log: Vulna in front of the shop's API and its
# pages as a second upstream, with a slow catalogue and some failing images.
Output "cli.mp4"
Set Shell zsh
Set FontSize 34
Set Width 2480
Set Height 1400
Set Padding 48
Set TypingSpeed 45ms
Set Theme { "background": "#111317", "foreground": "#d7dde5", "cursor": "#5ee6eb", "black": "#1b1e23", "red": "#ff6b4a", "green": "#9be37b", "yellow": "#e6e36b", "blue": "#6bb8ff", "magenta": "#c79bff", "cyan": "#5ee6eb", "white": "#d7dde5", "brightBlack": "#6b7380", "brightRed": "#ff8a6e", "brightGreen": "#b6f09a", "brightYellow": "#f0ee8f", "brightBlue": "#8ccaff", "brightMagenta": "#d7b6ff", "brightCyan": "#8ff0f3", "brightWhite": "#ffffff" }

Hide
Type "cd ${DEMO_WORK} && clear"
Enter
Show
Sleep 800ms
Type "cat vulna.toml"
Sleep 400ms
Enter
Sleep 3s
Type "vulna --arm -p 19400 --panel-port 19401"
Sleep 500ms
Enter
Wait+Screen@20s /2 loaded, ARMED/
Sleep 6s
Ctrl+C
Sleep 1.2s
