"""Settings of dmgbuild: the window that shows Fluxio, an arrow and the Applications folder."""
# `defines` is given by dmgbuild: the values passed with -D.
app = defines["app"]  # noqa: F821
background = defines["background"]  # noqa: F821

format = "ULFO"
filesystem = "APFS"
files = [(app, "Fluxio.app")]
symlinks = {"Applications": "/Applications"}
icon_locations = {"Fluxio.app": (170, 190), "Applications": (490, 190)}
window_rect = ((200, 200), (660, 400))
default_view = "icon-view"
icon_size = 128
text_size = 13
