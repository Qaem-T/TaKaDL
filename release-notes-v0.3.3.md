TaKaDL v0.3.3

- Chrome extension: download links now open in a new tab next to the current tab, with a centered card, and can close back to the original tab.
- Fixed the Windows sign-in autostart: after sign-in the app stays minimized in the tray with only the tray icon and no taskbar button; left-clicking the tray icon (or "Open App") now opens the real window at its normal position on screen, with the normal title bar (close, maximize, minimize). The taskbar preview with the window-control buttons no longer appears over the taskbar icon, and clicking the taskbar button does not open the off-screen window.
- Closing the window (X) now hides it to the tray through winit (never hidden completely), keeps downloads running, removes the taskbar button, and a later tray icon click reopens it at the previous on-screen position.
- Window restore/position is managed by egui viewport commands, so winit's window state stays consistent; the taskbar button is added/removed via the taskbar API only.
- The tray right-click menu is Open App / Pause All / Resume All / Exit App.
- The app icon is now embedded in the EXE (Explorer, taskbar, and tray).
- README updated for the tray icon menu names and for autostart behavior.
