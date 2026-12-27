# Glass Folders 2.0

Organize Windows 11 desktop shortcuts in translucent cards. Glass Folders uses Rust, Direct2D, Direct3D 11 and Windows Composition.

## Start here

Download the Windows x64 ZIP from Releases. Extract it to a permanent writable location, exit any older instance from the notification area and run glass-folders.exe. The executable is unsigned. No installer is required.

Open the tray icon to create a folder, change appearance, switch workspaces or exit. If the icon is hidden, look in the taskbar overflow menu. If you move the app after enabling startup, toggle Start with Windows off and on in the new location.

## Everyday controls

| Action | Control |
| --- | --- |
| Open a shortcut | Click its icon |
| Move a shortcut | Drag it to another ordinary card, or use Move to Folder |
| Add shortcuts | Drop files on a card, or use its right-click menu |
| Rename a card | Double-click the title |
| Move a card | Drag its background or title. Nearby edges snap into alignment |
| Resize | Long press or choose Resize Folder, then drag the highlighted edges |
| Rearrange the whole desktop | Toggle Edit all folders in the tray, then toggle it off when done |
| See all items | Click the overflow tile or use Open Folder Popup |
| Browse a popup | Wheel to page, arrows to select, Home or End to jump, Enter to open, Esc to close |
| Reorder | Drag within a popup |
| Search the current workspace | Ctrl+Alt+Space, type a name, then use arrows and Enter |
| Undo | Ctrl+Alt+Z restores up to 20 changes in this session |

Search and Undo also appear in the tray menu if another application uses the shortcut.

## Appearance

Choose Crystal, Frosted or Smoky. Drag a slider to preview changes on the desktop, or use Up and Down to choose a row and Left and Right to adjust it. Done, Enter and Esc close the panel with changes applied. Right-click a folder to override its tint. Use global removes the override.

Cards sample the wallpaper on their own monitor for title contrast and tint. The renderer assumes a filled wallpaper. Span, tiled, slideshow and live wallpapers can differ from the sampled image. Optional fading dims cards while an application is active and restores them on hover.

## Workspaces and smart folders

New workspaces start empty. Each holds its own cards, sizes, positions and shortcuts. Global style and behavior are shared. Switch back to Default to see your original cards.

New Folder > Smart folder from directory mirrors the top level of a directory. It refreshes in the background about every five seconds. Edit the files in Explorer. Removing a card leaves the directory and files intact. An unavailable directory may show the previous listing until it reconnects.

## Backups and upgrades

Use Workspaces > Export all layouts to save a dated TOML file. Import replaces all workspaces after confirmation. Only import trusted files. Layouts contain local paths and launch targets. They do not contain copies of your documents or programs.

The normal layout is stored in %APPDATA%\GlassFolders\config.toml. A valid config.toml beside the executable takes precedence for portable use. Copy that file along with the executable when upgrading portable installations. Existing 0.1.0 layouts with a folders list load directly. Save a separate copy before downgrading, as older versions do not preserve inactive workspaces.

A successful save keeps the previous valid layout as config.toml.bak. If loading fails, Glass Folders preserves the unreadable file with an .invalid suffix and tries the backup. If neither file is usable, restore a known good layout before restarting.

## Build and test

Use Rust with the Windows x64 MSVC toolchain, Visual Studio C++ build tools and Windows SDK.

    cargo build --locked --release
    cargo test --locked
    cargo test --locked desktop_smoke -- --ignored

The last command requires an interactive desktop and GPU. It briefly opens temporary test cards, a popup and the appearance panel, using an isolated layout.
