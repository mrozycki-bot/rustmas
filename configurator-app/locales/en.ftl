# English (default / fallback) messages for Rustmas Configurator.
# Add a new language by adding `<bcp47>.ftl` in this directory (e.g. `de.ftl`).

-app-name = Rustmas Configurator

app-title = { -app-name }

# Views & capture steps
view-front = front
view-right = right
view-back = back
view-left = left

view-label-front = Front
view-label-right = Right
view-label-back = Back
view-label-left = Left

step-light-off = the off picture of light { $index }
step-light-on = the on picture of light { $index }
step-reference = the reference picture
step-complete = nothing, as the view is complete

# Screen 1: Server
server-intro = Captures the positions of the lights with this phone's camera. Connect to the Rustmas backend, which has to be reachable from the phone.
server-address-label = Address of the backend
server-settle-label = Wait after setting the lights (milliseconds)
server-settle-hint = Raise it if the pictures lag behind the lights.
server-native-camera-label = Use the native camera (locks exposure, white balance and focus where the phone allows)
server-camera-hint = If the pictures are poor or the lights are not found, try the other camera.
server-connect = Connect
server-connecting = Connecting...
server-invalid-settle = the wait is a number of milliseconds
server-local-network-denied = { $error }. The app has no permission to reach the local network: allow it in the settings of the phone

# Screen 2: Sessions
sessions-title = Sessions
sessions-refresh = Refresh
sessions-server = Server
sessions-new-title = New capture
sessions-kind-3d = 3D: four sides of the tree
sessions-kind-2d = 2D: lights laid out flat, one side
sessions-light-count-label = Number of lights
sessions-light-count-invalid = The number of lights is from 1 to { $max }
sessions-debug-images-label = Keep the debug images
sessions-space-both = Estimated space: { $required } ({ $available } available)
sessions-space-required = Estimated space: { $required }
sessions-space-available = Available space: { $available }
sessions-start = Start
sessions-empty = There are no sessions yet.
sessions-state-active = holds the lights
sessions-state-damaged = damaged
sessions-summary-prefix = { $kind } session, { $count } lights.{ " " }
sessions-summary-views = { $completed } of { $total } views captured. { $size }{ " " }
sessions-redo-view = redo { $view }
sessions-redo-chosen = Capture the chosen views again
sessions-resume = Resume
sessions-result = Result
sessions-release = Release the lights
sessions-delete = Delete
sessions-delete-confirm = Yes, delete it with all its pictures (no undo)
sessions-delete-cancel = No
sessions-no-physical-endpoints = No physical light controllers are configured on the backend. Lights will only turn on if connected via the visualizer API (otherwise check the `lights` list in Rustmas.yaml).

# Screen 3: Capture
capture-view-of = { $view } ({ $index } of { $total })
capture-progress-counts = Light { $done } of { $total }, { $found } found
capture-elapsed = Elapsed: { $elapsed }
capture-eta = ETA: { $eta }
capture-stop = Stop
capture-stopping = Stopping...
capture-start = Start
capture-continue = Continue
capture-try-again = Try again
capture-skip-light = Skip light { $index }
capture-ok = OK
capture-no-video = there is no video element

# Screen 4: Result
result-title = Session { $id }
result-reading = Reading the session...
result-computing = Computing the positions...
result-not-available = The positions cannot be computed yet: { $reason }
result-missing-views = The positions cannot be computed yet: missing completed views: { $views }
result-positions-summary = { $found } lights have a position, { $missing } have none.
result-view-not-captured = not captured
result-view-completed = { $detected } of { $total } detected, { $skipped } skipped, { $rejected } rejected
result-review = Review
result-trunk-both = The middle is the trunk, as you marked it.
result-trunk-front-only = From the front, the middle is the trunk, as you marked it. From the sides it is halfway between the outermost lights: mark the trunk in the right or left view too.
result-trunk-side-only = From the sides, the middle is the trunk, as you marked it. From the front it is halfway between the outermost lights: mark the trunk in the front or back view too.
result-trunk-none = The middle is halfway between the outermost lights. If the trunk is somewhere else, mark it.
result-mark-trunk = Mark the trunk
result-apply = Apply: make these the active points
result-back = Back to the sessions

applied-replaced = Replaced the active points, there are { $count } now. The previous points file has been copied to { $backup } on the backend
applied-reloaded = Restarted the animation { $animation }
applied-turned-off = The animation { $animation } couldn't be started with the new points and has been turned off: { $reason }
applied-visualizer-hint = A visualizer open in a browser needs a page reload to show the new positions

# Screen 5: Review
review-back = Back
review-view-heading = { $view } view
review-loading = Loading the picture...
review-outdated = The view has been captured again meanwhile; the new detections are shown
review-counts = { $found } found, { $missing } not found, { $rejected } rejected
review-hint = Green: found. Red: not found. Crossed: rejected. Tap a green ring to reject that detection (a reflection, something which moved), tap a crossed one to take it back.
review-one-by-one = Light by light

# Marking the trunk
trunk-heading = Trunk, { $view }
trunk-done = Done
trunk-remove = Remove
trunk-saving = Saving...
trunk-marked = marked
trunk-not-marked = not marked
trunk-outdated = The view has been captured again meanwhile; the new picture is shown
trunk-hint = Tap the trunk, at any height. If it is hidden and the tree stands straight, tap its tip. Mark it in one picture from the front or back and in one from the right or left. Tap again to move the mark, then tap Done and apply.

# Screen 6: single lights
lights-heading = Light { $index } (0 to { $last })
lights-found = Found (confidence { $confidence }%)
lights-rejected = Rejected (confidence { $confidence }%)
lights-not-found = Not found (confidence { $confidence }%)
lights-skipped = Skipped: no picture
lights-previous = Previous
lights-next = Next
lights-reject = Reject
lights-restore = Restore
lights-close-up = Close-up
lights-whole = Whole picture
lights-loading = Loading the picture...
lights-hint = The picture with only this light on. Green: the detection is used. Red: not found or rejected. Reject a detection which is not this light (a reflection, something which moved).

# Aiming & directions
side-front = from the front
side-right = from the right (90 degrees counterclockwise around the tree from the front)
side-back = from the back (opposite the front)
side-left = from the left (90 degrees clockwise around the tree from the front)

aim-position = Position the phone to capture the lights, and keep it still afterwards. All lights are on. Tap Start when ready.
aim-position-side = Position the phone to capture the lights { $side }, and keep it still afterwards. All lights are on. Tap Start when ready.
aim-camera-reopened = The camera has been opened again, and it may not be the same one as before. Check that it is exactly where it was: all pictures of a view must be taken from the same spot. (If it isn't, stop: resuming captures this view again.) Tap Continue when ready.

# Spoiled off-picture reasons
spoiled-unknown = nothing is known about its off picture
spoiled-camera-reopened = the camera has been opened again
spoiled-user-asked = things may have changed while you were asked
spoiled-too-old = more than a minute has passed since the off picture

# Driver events
event-session-recovered = The session had been created although the answer got lost: { $session }
event-session-already-active = The session is active already. Make sure that nothing else is capturing it
event-debug-images-unavailable = The session was created without debug images, which cannot be changed anymore
event-view-already-complete = The { $view } view is complete already, with { $detected } of { $total } lights detected
event-unfinished-view-redone = Capturing the { $view } view again was not finished, so it is done now
event-camera-reopening = Opening the camera again
event-picture-failed = Cannot take a picture: { $reason }
event-light-skipped = Skipped light { $index } of the { $view } view
event-light-giving-up = Light { $index } could not be turned on in { $attempts } attempts: { $error }
event-retaking = Taking both pictures of light { $index } again, as { $reason }
event-lights-not-set = The lights could not be set for { $step }: { $reason }
event-cannot-set-lights = Cannot set the lights for { $step }: { $error }. Trying again...
event-taking-lights-again = Taking the lights again
event-looking-again = Looking at the session again: { $error }
event-step-refused = { $step } of the { $view } view: { $error }
event-start-refused = Starting the { $view } view: { $error }
event-trying-again = { $error }. Trying again...
event-listing-failed = Listing the sessions: { $error }
event-create-failed = Creating the session: { $error }
event-outage-begun = { $error }. Trying again until it works
event-outage-continues = Still no answer after { $seconds }s: { $error }
event-outage-over = The backend answers again
event-view-complete = The { $view } view is complete: { $detected } of { $total } lights detected, { $skipped } skipped
event-skipped-lights = Skipped lights of the { $view } view: { $lights }
event-skipped-lights-unknown = Some lights of the { $view } view were skipped (unknown which: { $error })
event-few-lights-found = Less than half of the lights were found from the { $view }. If that is unexpected, check that the lights work, look at the reference picture, and capture the view again
event-lights-released = Released the lights
event-could-not-release = Could not release the lights: { $error }. The backend gives them back after its idle timeout

# Driver problems
problem-camera-cannot-open = The camera cannot be opened: { $reason }. Check it, but keep the phone where it was, as all pictures of a view must be taken from the same spot
problem-view-lost = { $reason }. The { $view } view has to be captured again from its first light
problem-camera-changed = { $reason }. This may be another camera, and its pictures cannot be mixed with the earlier ones: the { $view } view has to be captured again from its first light
problem-lights-busy = Cannot take the lights: { $error }. Release the other session, or wait until it gives up the lights
problem-lights-cannot-turn-on = The lights cannot be turned on: { $error }. Please check them
problem-lights-cannot-turn-on-conflicts = The lights cannot be turned on: { $error }
problem-backend-keeps-failing = The backend keeps failing: { $error }
problem-lights-cannot-be-set = The lights cannot be set: { $error }. Please check them
problem-view-cannot-start = The { $view } view cannot be started: { $error }
problem-view-keeps-being-replaced = The started view keeps being replaced. Is something else capturing this session?
problem-lights-cannot-be-set-for = The lights cannot be set for { $step } of the { $view } view: { $error }. Please check them
problem-requests-keep-failing = Requests for { $step } of the { $view } view keep failing: { $error }
problem-backend-keeps-refusing = The backend keeps refusing { $step } of the { $view } view: { $error }. Is something else using it, or is its idle timeout very short?
problem-picture-too-large = { $step } of the { $view } view was refused as too large: { $error }. Please fix that, keeping the phone where it is
problem-upload-keeps-failing = This keeps failing: { $error }. Check the camera, keeping the phone where it was, and the backend
problem-pictures-retaken-often = The pictures of light { $index } of the { $view } view have to be taken again and again, as { $reason }. Please check the camera, the lights, the network and the backend, keeping the phone where it is

# Camera descriptions & lock names
camera-name-back = back
camera-name-front = front
camera-lock-exposure = exposure
camera-lock-white-balance = white balance
camera-lock-focus = focus

camera-desc-native = { $width }×{ $height } ({ $name })
camera-desc-webview = { $width }×{ $height }
camera-desc-webview-scaled = { $width }×{ $height } → { $uploadWidth }×{ $uploadHeight }
camera-locks-none = · all auto
camera-locks-all = · locked: { $locked }
camera-locks-partial = · locked: { $locked } · auto: { $automatic }

# Camera & plugin errors
camera-err-no-window = there is no window
camera-err-no-document = there is no document
camera-err-no-canvas-2d = the canvas has no 2d context
camera-err-no-media-devices = the web view has no camera access
camera-err-no-pictures = the camera does not deliver pictures
camera-err-no-video-track = the camera has no video track
camera-err-jpeg-encode = the picture could not be encoded as a JPEG
camera-err-timeout-locking = locking took more than { $seconds } seconds
camera-err-timeout-video = starting the video took more than { $seconds } seconds
camera-err-timeout-frame = the next frame took more than { $seconds } seconds
camera-err-permission-android = The camera is not allowed. Allow the camera for this app in the settings of the phone (Settings, Apps, { -app-name }, Permissions), then try again
camera-err-permission-ios = The camera is not allowed. Allow the camera for this app in the settings of the phone (Settings, { -app-name }, Camera), then try again
camera-err-not-found = This device has no camera which can be used
camera-err-in-use = The camera cannot be used: another app may be using it. Close that app and try again
camera-err-no-desktop-native = there is no native camera on a computer
camera-err-no-camera = this device has no camera
camera-err-no-stream-config = the camera has no stream configurations
camera-err-disconnected = the camera was disconnected
camera-err-device-error = the camera failed (error { $code })
camera-err-did-not-open = the camera did not open
camera-err-configure-failed = the camera could not be configured
camera-err-not-configured = the camera was not configured
camera-err-no-usable-size = the camera has no usable size
camera-err-preview-failed = the preview could not be shown
camera-err-cannot-use = the camera cannot be used
camera-err-cannot-deliver-frames = the camera cannot deliver frames
camera-err-not-open = the camera is not open
camera-err-frame-no-picture = the frame has no picture
camera-err-encode-failed = the picture could not be encoded
camera-err-encode-failed-detail = the picture could not be encoded: { $detail }
camera-err-closed = the camera was closed
camera-err-open-failed = the camera could not be opened
camera-err-no-picture = no picture

# Core & settings errors
error-no-server = there is no server address yet
error-not-an-address = not an address: { $detail }
error-expected-address = expected an address like http://192.168.1.10:8081/
error-settle-too-large = the settle time is at most 10000 milliseconds
error-cannot-save-settings = cannot save the settings: { $detail }
error-capture-already-running = a capture is running already
error-cannot-start-capture = cannot start the capture: { $detail }
error-picture-not-base64 = the picture is not base64: { $detail }
error-picture-not-jpeg = the picture is not a JPEG
error-picture-wrong-size = the picture is { $actualWidth }x{ $actualHeight }, not the { $expectedWidth }x{ $expectedHeight } that was said
error-app-gone = the app does not answer anymore

error-no-answer = no answer from the backend: { $detail }
error-api = { $message } (HTTP { $status })
error-api-too-large = { $message } (HTTP 413). A reverse proxy in front of the backend may need a higher limit for request bodies (for nginx: client_max_body_size 15m)
error-api-missing-views = missing completed views: { $views } (HTTP { $status })
error-unexpected = unexpected answer (HTTP { $status }): { $detail }
error-unexpected-too-large = unexpected answer (HTTP 413): { $detail }. A reverse proxy in front of the backend may need a higher limit for request bodies (for nginx: client_max_body_size 15m)
error-unexpected-client = unexpected answer (HTTP { $status }): { $detail }. Check that the server address is that of the Rustmas backend
error-invalid-session-id = "{ $id }" is not a session ID

error-cmd-create-client = cannot create the client: { $detail }
error-cmd-list-sessions = cannot list the sessions: { $detail }
error-cmd-read-session = cannot read the session: { $detail }
error-cmd-delete-session = cannot delete the session: { $detail }
error-cmd-release-lights = cannot release the lights: { $detail }
error-cmd-compute-positions = cannot compute the positions: { $detail }
error-cmd-apply-positions = cannot apply the positions: { $detail }
error-cmd-read-detections = cannot read the detections: { $detail }
error-cmd-read-reference = cannot read the reference picture: { $detail }
error-cmd-read-light-picture = cannot read the picture of the light: { $detail }
error-cmd-reject-detections = cannot reject the detections: { $detail }
error-cmd-restore-detections = cannot restore the detections: { $detail }
error-cmd-mark-trunk = cannot save where the trunk is: { $detail }
