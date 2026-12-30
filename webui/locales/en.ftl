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
tab-playlists = Playlists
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
params-lights-off = The lights are off. Pick an animation or a playlist to turn them on.
params-none = This animation has no parameters.
params-actions = Actions
params-reload = Reload
params-reload-hint = Reload the plugin from disk
params-reset = Reset
params-reset-hint = Back to the last saved values
params-save = Save
params-save-entry = Update entry
params-entry = Entry { $position } of { $name }
params-entry-hint = Changes last until this entry ends. “Update entry” keeps them in the playlist.
params-add = Add to playlist
params-add-pick = With these settings, to…
# $next is the animation picked, $current the one playing.
switch-prompt = Switch to { $next }? Your unsaved changes to { $current } will be lost.
switch-confirm = Switch
switch-save-first = Save, then switch
switch-keep = Keep editing

## Playlists

playlists-none = No playlists yet
playlists-none-hint = A playlist plays several animations in turn, each with its own settings.
playlists-all = All playlists
playlist-new = New playlist
playlist-empty = Empty
# $length is the total, such as “1 h 5 min”.
playlist-about = { $count ->
    [one] { $count } animation, { $length }
   *[other] { $count } animations, { $length }
}
# Follows playlist-about or playlist-empty.
playlist-shuffled = , shuffled
playlist-play-name = Play { $name }
playlist-play = Play
playlist-name = Playlist name
playlist-shuffle = Shuffle
playlist-add = Add
playlist-add-to = Add to { $name }
playlist-back = Back to the playlist
playlist-no-entries = Nothing here yet. Add animations, or use “Add to playlist” under the parameters to add one with the settings it has now.
playlist-delete = Delete playlist
playlist-delete-question = Delete { $name }? This can't be undone.
playlist-delete-confirm = Delete
playlist-delete-keep = Keep
entry-unavailable = Not installed, skipped
entry-shorter = Shorter
entry-longer = Longer
entry-play = Play this now
entry-up = Move up
entry-down = Move down
entry-remove = Remove from playlist
duration-minutes = { $count } min
duration-hours = { $count } h

# What plays: “Evening mix 2/6, 4:12 left”. The short one goes into the bottom bar of a phone.
playlist-left = { $time } left
playlist-left-short = { $time } left
playlist-paused = staying on this one
playlist-waiting = waiting for the capture
playlist-previous = Previous animation
playlist-next = Next animation
playlist-pause = Stay on this animation
playlist-continue = Continue the playlist

done-playlist-add = { $animation } added to { $playlist }
done-playlist-delete = { $name } deleted
error-play = Couldn't play { $name }
error-step = Couldn't switch to another animation
error-pause = Couldn't pause or continue the playlist
error-playlists-load = Couldn't load the playlists
error-playlist-create = Couldn't create the playlist
error-playlist-delete = Couldn't delete { $name }
error-playlist-change = Couldn't change the playlist
error-playlist-stale = Someone else has just changed this playlist. It is shown as it is now, and your change was not made.
error-playlist-add = Couldn't add { $animation } to { $playlist }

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
done-save-entry = Entry updated
done-reset = Back to the saved values
done-reload = Animation reloaded
done-trigger = Sent “{ $name }”
dismiss = Dismiss
lights-reserved = The lights are in use by a capture session
stopped-crashed = { $name } crashed and was stopped.
stopped-timed-out = { $name } took too long to respond and was stopped.
stopped-out-of-memory = { $name } needed too much memory and was stopped.
stopped-invalid-data = { $name } returned invalid data and was stopped.
stopped-detail = The lights are off. Pick an animation to turn them on.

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
settings-captures = Captures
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

capture-review = Review
capture-mark-trunk = Mark the trunk

review-back = Back to the capture
review-view-front = Front view
review-view-right = Right view
review-view-back = Back view
review-view-left = Left view
review-what = What to look at
review-detections = Detections
review-trunk = Trunk
review-no-pictures = There are no pictures of this view to look at.
review-recalculating = This capture is being recalculated, and can be changed when that is done.
review-outdated = This view has changed in the meantime. It is shown as it is now, and your change was not made.
review-filter = Lights shown
review-all = All { $count }
review-to-check = To check { $count }
review-not-found = Not found { $count }
review-rejected = Rejected { $count }
review-choose = Click a ring to see that light alone, in its own picture.
review-light = Light { $index }
# $confidence is in percent.
review-light-found = Found. Confidence { $confidence } %.
review-light-to-check = Confidence { $confidence } %. You rejected it before the recalculation, now it is found here.
review-light-rejected = You rejected it. Confidence { $confidence } %.
review-light-not-found = Not found in its picture.
review-light-skipped = Skipped, it has no picture.
review-reject = Reject
review-accept = Accept
review-previous = Previous
review-next = Next
review-keys = Keys: ← and → for the previous and next light, R to reject, A to accept.

trunk-marked = Marked.
trunk-not-marked = Not marked.
trunk-hint = Click the trunk, at any height, or the tip of a straight tree. Mark it once from the front or back, and once from the right or left.
trunk-remove = Remove the mark

captures-title = Captures
captures-intro = Where the lights are on the tree. New ones are made with the phone app.
captures-none = There are no captures yet. Make one with the Rustmas app on a phone: it takes pictures of the tree from four sides while the lights go on one by one, and finds them in the pictures.
captures-example = The example layout is in use. To see your own tree here, use a capture.
# $used and $free are sizes with their unit, such as 4.9 GB.
captures-space = Captures take { $used }, { $free } are free.
captures-space-used = Captures take { $used }.
captures-show-archived = Show { $count } archived
captures-hide-archived = Hide archived

capture-imported = Imported points
capture-3d = 3D
capture-2d = 2D
capture-lights = { $count ->
    [one] { $count } light
   *[other] { $count } lights
}
capture-pictures = pictures, { $size }
capture-no-pictures = no pictures
capture-positions-only = positions only

# Marks of a capture.
capture-in-use = In use
capture-changed = Changed since applied
capture-damaged = Damaged
capture-active = Being captured
capture-incomplete = Incomplete: { $done } of { $total } views
capture-recalculating = Recalculating: { $percent } %
capture-recalculation-failed = Recalculation failed
capture-to-check = { $count } to check
capture-older = Older algorithm
capture-archived = Archived

capture-use = Use this capture
capture-apply-changes = Apply changes
capture-open = Open
capture-back = Back to the captures
capture-unknown = There is no such capture. It may have been deleted.
capture-active-hint = This capture is going on. It can be looked at and changed when it gives the lights back.

capture-edit = Edit name
capture-name = Name
capture-description = Description
capture-save = Save
capture-cancel = Cancel

capture-positions = Positions
capture-positions-incomplete = The positions can be computed when every view has been captured. Go on with the phone app.
capture-from-front = From the front
capture-from-right = From the right
capture-legend-this = this capture
capture-legend-in-use = in use now
capture-legend-middle = middle
capture-positions-count = { $missing ->
    [0] All { $count } lights have a position
   *[other] { $count } lights have a position, { $missing } have none
}
capture-download = Download CSV

capture-views = Views
capture-view-counts = { $found } found, { $rejected } rejected
capture-view-missing = Not captured

capture-middle = Middle of the tree
capture-middle-x = Left to right:
capture-middle-z = Front to back:
capture-middle-trunk = the trunk, as you marked it.
capture-middle-lights = halfway between the outermost lights.
capture-offset = Move by hand
capture-offset-hint = The point which becomes the middle. The tree reaches from about −1 to 1.
capture-offset-invalid = Enter numbers from −1000 to 1000.

capture-calculation = Calculation
capture-calculation-pictures = A newer algorithm finds lights in the pictures. Rejected lights which it finds somewhere else will be shown to you again.
capture-calculation-detections = A newer algorithm computes positions from the lights which were found.
capture-calculation-no-pictures = This is the latest version possible without pictures.
capture-calculation-latest = Already at the latest version.
capture-calculation-progress = Finding the lights: { $done } of { $total } pairs of pictures
capture-calculation-cancel = Cancel
# $reason comes from the backend, in English.
capture-calculation-failed = Finding the lights again failed, and nothing has changed: { $reason }
capture-recalculate-pictures = Recalculate from pictures
capture-recalculate-detections = Recalculate from detections
capture-recalculate-positions = Only the positions

capture-storage = Storage
capture-storage-pictures = Pictures take { $size }. Without them the positions stay, but detections can no longer be reviewed.
capture-storage-no-pictures = This capture has no pictures anymore.
capture-storage-in-use = Use another capture first to archive or delete this one.
capture-storage-archived = Take it back from the archive to use or change it.
capture-archive = Archive
capture-unarchive = Take back from the archive
capture-delete-pictures-ask = Delete pictures…
capture-delete-pictures = Delete the pictures
capture-delete-pictures-question = Delete all pictures of this capture, { $size }? Its positions stay, but nobody can look at the detections anymore, or find the lights again with a better algorithm. This can't be undone.
capture-delete-ask = Delete capture…
capture-delete = Delete the capture
capture-delete-question = Delete this capture with its positions and everything else, { $size }? This can't be undone.
capture-delete-imported-question = Delete these positions? This can't be undone.
capture-delete-active-question = This capture is going on! Stop it and delete everything, { $size }? This can't be undone.
capture-delete-damaged-question = Delete this damaged capture with everything in it? This can't be undone.

done-capture-apply = The lights use this capture now
done-capture-recalculate = Positions computed
done-capture-delete = Capture deleted
done-capture-delete-pictures = Pictures deleted
error-captures-load = Couldn't load the captures
error-capture-load = Couldn't load the capture
error-capture-apply = Couldn't use the capture
error-capture-save = Couldn't save the change
error-capture-download = Couldn't load the positions
error-capture-recalculate = Couldn't recalculate the capture
error-capture-cancel = Couldn't cancel
error-capture-archive = Couldn't change the archive
error-capture-delete = Couldn't delete the capture
error-capture-delete-pictures = Couldn't delete the pictures

language-title = Language
language-intro = The language of this page. Animations are shown in it where they have been translated.
# $language is the name of the browser's language that is used.
language-automatic = Automatic ({ $language })

## Schedule. Days, dates and times come from the page's language.

settings-schedule = Schedule
schedule = Schedule
schedule-intro = Turns the lights on and off by itself. Outside these times they are off.
schedule-loading = Loading the schedule…
# Shown when the browser is in another time zone than the backend.
schedule-zone = All times are in the time zone of the lights: { $zone }.
schedule-follow = Follow the schedule
schedule-empty = Nothing is scheduled
schedule-empty-about = The lights play whatever you pick until you turn them off.
schedule-add = Add a time
schedule-paused = The schedule is paused. The lights stay as they are until you change them.
schedule-all-off = All times are switched off, so the schedule does nothing. The lights stay as they are until you change them.
schedule-week = The next seven days
schedule-today = Today
schedule-from = from { $time }
schedule-to = to { $time }
schedule-times = Times
schedule-times-about = Where two overlap, the higher one wins.
schedule-now = Now
schedule-on = On
schedule-edit = Edit
schedule-up = Higher priority
schedule-down = Lower priority

# A time of the schedule in words: “Weekends, 15:00 ±30 min to 23:30 ±15 min”.
schedule-range = { $from } to { $to }
schedule-every-day = Every day
schedule-weekdays = Weekdays
schedule-weekends = Weekends
schedule-with-weekly = with the weekly times
schedule-without-weekly = instead of the weekly times

# What the schedule does now. $time is “22:51”, “tomorrow 16:12”, “Sat 15:20” or “12 Dec 16:00”.
schedule-playing = { $name } is playing.
schedule-dark = The lights are off.
schedule-until = On schedule until { $time }
schedule-as-planned = On schedule
schedule-starts = { $name } starts { $time }
schedule-nothing-else = Nothing else is scheduled
schedule-held = Changed by hand, until { $time }
schedule-held-forever = Changed by hand
schedule-tomorrow = tomorrow { $time }
schedule-until-tomorrow = tomorrow { $time }
schedule-return = Return to schedule
schedule-return-short = Return

# The editor of one time.
schedule-edit-title = Edit time
schedule-back = Back to the schedule
schedule-what = What plays
schedule-one-animation = One animation, with its saved settings
schedule-repeats = Repeats
schedule-weekly = Every week
schedule-on-dates = On specific dates
schedule-days = Days
schedule-date = Date
schedule-first-date = First date
schedule-last-date = Last date
schedule-last-date-about = The same date for a single day.
schedule-keep-day = Also keep the weekly times on this day
schedule-keep-days = Also keep the weekly times on these days
schedule-between = Only between these dates
schedule-start = Start
schedule-start-time = Start time
schedule-end = End
schedule-end-time = End time
schedule-random = Random range
schedule-exactly = Exactly
schedule-starts-at = Starts at { $time }
schedule-starts-between = Starts between { $from } and { $to }
schedule-ends-at = ends at { $time }
schedule-ends-between = ends between { $from } and { $to }
schedule-next-day = the next day
schedule-is-random = The exact time is random.
schedule-is-random-daily = The exact time is random, and different every day.
schedule-passed = These dates have passed.
schedule-save = Save
schedule-cancel = Cancel
schedule-delete = Delete

schedule-invalid = Fill in all dates and times.
schedule-no-days = Pick at least one day.
schedule-last-before-first = The last date is before the first.
schedule-too-short = This is { $length } long, not longer than its two random ranges together ({ $ranges }), so it could end before it starts.
schedule-no-playlist = This playlist no longer exists. Pick something else.
schedule-not-installed = This animation is not installed, so the lights stay off then.
schedule-meets = This meets “{ $name }” at { $time }, but with another random range, so there may be a gap or an overlap. The same range keeps them joined.

done-schedule-save = Schedule saved
done-schedule-delete = Deleted from the schedule
error-schedule-load = Couldn't load the schedule
error-schedule-check = Couldn't check these times
error-schedule-change = Couldn't change the schedule
error-schedule-stale = Someone else has just changed the schedule. It is shown as it is now, and your change was not made.
error-schedule-return = Couldn't return to the schedule
error-playlist-scheduled = { $name } is used in the schedule. Change that first.
