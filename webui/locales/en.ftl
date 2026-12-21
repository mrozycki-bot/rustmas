# English messages of the Rustmas WebUI: the default, and the fallback of every message.
# A new language is a new `<language>.ftl` here (`de.ftl`) with the same messages and
# `language-name` in that language. `just ci` checks that every file has the messages of this one.
# Animations translate their own names and parameters: see `i18n/src/plugin.rs`.

# The name of this language, in it, for the language picker.
language-name = English

loading = Loading…
lights-off = Lights off

## Top bar

now-playing = Now playing
turn-off = Off
turn-off-label = Turn the lights off
settings = Settings
controls = Controls
controls-hide = Hide controls

## Tabs of the controls sheet (phone)

tab-animations = Animations
tab-parameters = Parameters
tab-view = View

## Animations panel

animations-search = Search animations
animations-search-placeholder = Search { $count } animations
animations-filter = Filter animations
animations-loading = Loading animations…
animations-none = No animation here.
animations-no-match = No animation matches “{ $query }”.
animations-test-tag = test
filter-all = All
filter-rainbow = Rainbow
filter-3d = 3D
filter-audio-midi = Audio & MIDI
filter-interactive = Interactive
filter-testing = Testing

## Parameters panel

params-panel = Animation parameters
params-unsaved = Unsaved
params-lights-off = The lights are off. Pick an animation to turn them on.
params-none = This animation has no parameters.
params-actions = Actions
params-reload = Reload
params-reload-hint = Reload the plugin from disk
params-reset = Reset
params-reset-hint = Back to the last saved values
params-save = Save
# $next is the animation picked, $current the one playing.
switch-prompt = Switch to { $next }? Your unsaved changes to { $current } will be lost.
switch-confirm = Switch
switch-save-first = Save, then switch
switch-keep = Keep editing

## Parameter controls

speed-reverse = ◀ Reverse
speed-paused = Paused
speed-fast = Fast ▶
color-warm-white = { $kelvin } K warm white
color-white = White
color-red = Red
color-green = Green
color-blue = Blue
color-custom = Custom…
color-custom-label = { $name }: custom colour

## Parameters added to animations by Rustmas (decorators in animation-utils)

param-speed_factor = Speed Factor
param-brightness_factor = Brightness
param-off_switch_state = State
param-off_switch_state-On = On
param-off_switch_state-Off = Off
param-off_switch_delay = Switch delay

## Event sources: events-<source>, and events-<source>-param-<parameter>

events-beat = Beats
events-fft = Audio
events-fft-param-device = Input device
events-midi = MIDI
events-midi-param-device = MIDI Input Device

## Toasts after actions

error-load-animations = Couldn't load the animations
error-load-parameters = Couldn't load the parameters
error-switch = Couldn't switch to { $name }
error-save = Couldn't save the parameters
error-turn-off = Couldn't turn the lights off
error-change-parameters = Couldn't change the parameters
error-reset = Couldn't reset the parameters
error-reload = Couldn't reload the animation
error-trigger = Couldn't send “{ $name }”
done-turn-off = Lights turned off
done-save = Parameters saved
done-reset = Back to the saved values
done-reload = Animation reloaded
done-trigger = Sent “{ $name }”
dismiss = Dismiss
lights-reserved = The lights are in use by a capture session

## Camera

camera = Camera
camera-view = Camera view
view-front = Front
view-right = Right
view-back = Back
view-left = Left
# $view is one of the view-… above, $key the keyboard shortcut.
view-button-hint = { $view } view ({ $key })
auto-rotate = Auto-rotate
zoom-out = Zoom out
zoom-in = Zoom in
camera-reset = Reset
drag-mode = Dragging on the tree
drag-orbits = Drag orbits
drag-paints = Drag paints
camera-hint = Drag the tree to orbit, pinch to zoom.

## The tree

scene-no-points = Couldn't load the positions of the lights.
scene-no-webgl2 = This browser can't draw the tree: it has no WebGL2.
scene-error = The tree can't be drawn: { $error }

## Settings

settings-close = Close settings
settings-sections = Settings sections
settings-back = Back
settings-events = Events
settings-animations = Animations
settings-language = Language

events-title = Event sources
events-intro = Beats, sound and MIDI that animations can react to.
events-restart = Restart events
events-loading = Loading the event sources…
events-none = No event source has settings.
events-restarted = Event sources restarted
error-events-load = Couldn't load the event sources
error-events-restart = Couldn't restart the event sources
error-events-change = Couldn't change the event sources

install-title = Install an animation
install-intro = A plugin is a .crab file.
install-choose = Choose a .crab file
install-drop = Drop a file here or choose one
install-busy = Installing…
install-button = Install animation
installed-title = Installed animations
installed-count = { $count ->
    [one] { $count } registered.
   *[other] { $count } registered.
}
installed-refresh = Refresh list
installed-remove = Remove
installed-remove-label = Remove { $name }
installed-keep = Keep
done-install = Installed { $name }
done-found = { $count ->
    [one] Found { $count } animation
   *[other] Found { $count } animations
}
done-remove = Removed { $name }
error-install = Couldn't install { $name }
error-refresh = Couldn't refresh the list
error-remove = Couldn't remove { $name }

language-title = Language
language-intro = The language of this page. Animations are shown in it where they have been translated.
# $language is the name of the browser's language that is used.
language-automatic = Automatic ({ $language })
