//! FAQ page texts.
pub const FAQ: &[(&str, &str)] = &[
    ("What does it do?", "One graphics card renders the game. The other one, with your monitor plugged in, generates the frames in between. \
For example, the game runs at 40 FPS and you see 75.\n\n\
Motion gets smoother, but the game itself does not run faster. The price is roughly 25-30 ms of extra latency. \
If the game already fills your monitor's refresh rate, generation takes a break."),
    ("How do I see the difference?", "1. Click \"Start test scene\" at the bottom of the panel.\n\
2. Press the big TURN ON button.\n\
3. Tick \"Compare\": left of the yellow line is the original, right of it is with generated frames.\n\n\
Watch the pillars and the floor tiles while the camera turns. Close the scene with Esc or the button in the panel."),
    ("How do I use it in a game?", "1. Set the game to borderless windowed mode.\n\
2. Pick the game window in section 1.\n\
3. In section 3 choose the card WITHOUT the monitor, click \"Pin\" and restart the game. You do this once per game; \"Reset\" gives the choice back to Windows.\n\
4. In the game press Ctrl+Alt+G. Press it again to turn it off."),
    ("Tray, autostart and profile", "The minimize button hides the panel in the tray. Click the icon to open it, right-click for a menu. The X button quits the program.\n\n\
\"Start with Windows\" launches it straight to the tray.\n\n\
\"Turn on automatically\" switches DualGPU on when the last selected game is in front and full screen. If you turn it off by hand, it stays off until the game is restarted.\n\n\
All settings and the last game are remembered."),
    ("Hotkeys", "Ctrl+Alt+G: turn on or off for the active game\n\
Ctrl+Alt+B: before/after comparison"),
    ("What is upscaling?", "Run the game in a smaller window, for example 1920x1080, and tick the box: the second card stretches the picture to the full screen and sharpens it. \
The game gets easier to run, but the picture is a little softer than native."),
    ("Something is wrong", "No picture or no frames: use borderless windowed mode and turn HDR off.\n\n\
Mouse feels heavy: that is the latency of frame generation. Turn it off, or lower the graphics settings so the game runs at a higher FPS.\n\n\
No visible difference: the game may already run at your monitor's refresh rate.\n\n\
Do not use it in online games with anti-cheat: an overlay on top of the game may be taken for a cheat."),
];
