# The icon of the window

`gamecraft.svg` is the source, drawn for this repository (no third-party art): a cube on two
hills under a sun. `gamecraft.png` is the same at 256 x 256 pixels, transparent outside the
rounded square; it is what the AppImage shows (`cargo xtask appimage`, `docs/releasing.md`).

The PNG is rendered from the SVG with a headless Chromium. Save this beside the SVG as
`render.html`:

```html
<!doctype html><html><head><style>html,body{margin:0;background:transparent}img{display:block;width:256px;height:256px}</style></head><body><img src="gamecraft.svg"></body></html>
```

and run, in this folder:

```sh
chromium --headless --disable-gpu --hide-scrollbars --default-background-color=00000000 \
  --window-size=256,256 --screenshot=gamecraft.png "file:///$PWD/render.html"
rm render.html
```
