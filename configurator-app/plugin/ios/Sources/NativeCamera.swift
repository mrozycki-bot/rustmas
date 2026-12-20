import AVFoundation
import CoreImage
import UIKit
import WebKit

struct CameraOpened: Encodable {
  let width: Int
  let height: Int
  let locked: [String]
  let automatic: [String]
  let name: String
}

struct CameraShot: Encodable {
  let data: String
  let width: Int
  let height: Int
}

struct CameraFailure: LocalizedError {
  let message: String
  var errorDescription: String? { message }
}

/// The back camera through AVFoundation, with a preview behind the web view, exposure, white
/// balance and focus locked as far as the camera allows, and frames which can be asked for by
/// time: the first frame whose presentation time is after the request.
///
/// The code is written against the documented API and compiled for the simulator, which has no
/// camera: it has not run on a device.
final class NativeCamera: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
  /// The longest side of a picture which is uploaded.
  private static let maxSide: CGFloat = 1920
  private static let jpegQuality: CGFloat = 0.92
  /// How long auto exposure, white balance and focus get to find their values.
  private static let settleSeconds = 1.5
  private static let frameTimeoutSeconds = 5.0

  private let session = AVCaptureSession()
  private let queue = DispatchQueue(label: "rustmas.native-camera")
  private let context = CIContext()
  private var device: AVCaptureDevice?
  private var output: AVCaptureVideoDataOutput?
  private var previewLayer: AVCaptureVideoPreviewLayer?

  private final class Waiting {
    let since: CMTime
    let completion: (Result<CameraShot, Error>) -> Void
    var done = false
    init(since: CMTime, completion: @escaping (Result<CameraShot, Error>) -> Void) {
      self.since = since
      self.completion = completion
    }
  }
  private var waiting: Waiting?

  private static func isPolish() -> Bool {
    for tag in Locale.preferredLanguages {
      let primary = tag.split(whereSeparator: { $0 == "-" || $0 == "_" }).first?.lowercased()
      if primary == "pl" { return true }
      if primary == "en" { return false }
    }
    return false
  }

  private static func msg(_ en: String, _ pl: String) -> String {
    isPolish() ? pl : en
  }

  /// Asks for the permission if needed, opens the camera and shows the preview in the web
  /// view's superview, behind it.
  func open(webView: WKWebView?, completion: @escaping (Result<CameraOpened, Error>) -> Void) {
    AVCaptureDevice.requestAccess(for: .video) { granted in
      guard granted else {
        completion(.failure(CameraFailure(message: NativeCamera.msg(
          "The camera is not allowed. Allow the camera for this app in the settings of the phone (Settings, Rustmas Configurator, Camera), then try again",
          "Brak uprawnień do aparatu. Zezwól tej aplikacji na dostęp do aparatu w ustawieniach telefonu (Ustawienia, Konfigurator Rustmas, Aparat), a następnie spróbuj ponownie"))))
        return
      }
      self.queue.async {
        do {
          let opened = try self.start(webView: webView)
          completion(.success(opened))
        } catch {
          self.stop()
          completion(.failure(error))
        }
      }
    }
  }

  private func start(webView: WKWebView?) throws -> CameraOpened {
    stop()
    guard
      let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back)
        ?? AVCaptureDevice.default(for: .video)
    else {
      throw CameraFailure(message: NativeCamera.msg("this device has no camera", "to urządzenie nie ma aparatu"))
    }
    self.device = device

    session.beginConfiguration()
    session.sessionPreset = session.canSetSessionPreset(.hd1920x1080) ? .hd1920x1080 : .high
    let input = try AVCaptureDeviceInput(device: device)
    guard session.canAddInput(input) else {
      throw CameraFailure(message: NativeCamera.msg("the camera cannot be used", "nie można użyć aparatu"))
    }
    session.addInput(input)
    let output = AVCaptureVideoDataOutput()
    output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
    output.alwaysDiscardsLateVideoFrames = true
    output.setSampleBufferDelegate(self, queue: queue)
    guard session.canAddOutput(output) else {
      throw CameraFailure(message: NativeCamera.msg("the camera cannot deliver frames", "aparat nie może dostarczać klatek"))
    }
    session.addOutput(output)
    self.output = output
    session.commitConfiguration()

    // Frames come upright for the orientation the screen has now, which stays while locked.
    let angle = DispatchQueue.main.sync { NativeCamera.rotationAngle() }
    if let connection = output.connection(with: .video) {
      if #available(iOS 17.0, *) {
        if connection.isVideoRotationAngleSupported(angle) { connection.videoRotationAngle = angle }
      } else if connection.isVideoOrientationSupported {
        connection.videoOrientation = NativeCamera.legacyOrientation(angle)
      }
    }

    DispatchQueue.main.sync { self.showPreview(behind: webView, angle: angle) }
    session.startRunning()
    Thread.sleep(forTimeInterval: NativeCamera.settleSeconds)

    let (locked, automatic) = try lock(device)
    let dimensions = CMVideoFormatDescriptionGetDimensions(device.activeFormat.formatDescription)
    var width = Int(dimensions.width)
    var height = Int(dimensions.height)
    // The frames are turned upright: for a portrait screen the sides are swapped.
    if angle == 90 || angle == 270 { swap(&width, &height) }
    let scale = min(1, NativeCamera.maxSide / CGFloat(max(width, height)))
    return CameraOpened(
      width: Int((CGFloat(width) * scale).rounded()),
      height: Int((CGFloat(height) * scale).rounded()),
      locked: locked, automatic: automatic, name: "back")
  }

  /// Degrees to turn the sensor's frames clockwise for the screen's orientation.
  private static func rotationAngle() -> CGFloat {
    let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
    switch scene?.interfaceOrientation ?? .portrait {
    case .landscapeRight: return 0
    case .landscapeLeft: return 180
    case .portraitUpsideDown: return 270
    default: return 90
    }
  }

  private static func legacyOrientation(_ angle: CGFloat) -> AVCaptureVideoOrientation {
    switch angle {
    case 0: return .landscapeRight
    case 180: return .landscapeLeft
    case 270: return .portraitUpsideDown
    default: return .portrait
    }
  }

  /// Locks what the camera lets us lock, and says what.
  private func lock(_ device: AVCaptureDevice) throws -> ([String], [String]) {
    try device.lockForConfiguration()
    defer { device.unlockForConfiguration() }
    if device.isExposureModeSupported(.locked) { device.exposureMode = .locked }
    if device.isWhiteBalanceModeSupported(.locked) { device.whiteBalanceMode = .locked }
    if device.isFocusModeSupported(.locked) { device.focusMode = .locked }
    var locked: [String] = []
    var automatic: [String] = []
    func sort(_ name: String, _ isLocked: Bool) {
      if isLocked { locked.append(name) } else { automatic.append(name) }
    }
    sort("exposure", device.exposureMode == .locked)
    sort("white balance", device.whiteBalanceMode == .locked)
    sort("focus", device.focusMode == .locked)
    return (locked, automatic)
  }

  /// Puts the preview behind the web view, and makes the web view see through.
  private func showPreview(behind webView: WKWebView?, angle: CGFloat) {
    guard let webView = webView, let host = webView.superview else { return }
    let layer = AVCaptureVideoPreviewLayer(session: session)
    layer.videoGravity = .resizeAspectFill
    layer.frame = host.bounds
    if let connection = layer.connection {
      if #available(iOS 17.0, *) {
        if connection.isVideoRotationAngleSupported(angle) { connection.videoRotationAngle = angle }
      } else if connection.isVideoOrientationSupported {
        connection.videoOrientation = NativeCamera.legacyOrientation(angle)
      }
    }
    host.layer.insertSublayer(layer, at: 0)
    previewLayer = layer
    webView.isOpaque = false
    webView.backgroundColor = .clear
    webView.scrollView.backgroundColor = .clear
    host.backgroundColor = .black
  }

  /// The first frame presented after this call, as a JPEG.
  func take(completion: @escaping (Result<CameraShot, Error>) -> Void) {
    queue.async {
      guard self.session.isRunning else {
        completion(.failure(CameraFailure(message: NativeCamera.msg("the camera is not open", "aparat nie jest otwarty"))))
        return
      }
      let wait = Waiting(since: CMClockGetTime(CMClockGetHostTimeClock()), completion: completion)
      self.waiting = wait
      self.queue.asyncAfter(deadline: .now() + NativeCamera.frameTimeoutSeconds) {
        if !wait.done {
          wait.done = true
          if self.waiting === wait { self.waiting = nil }
          let seconds = Int(NativeCamera.frameTimeoutSeconds)
          completion(.failure(CameraFailure(message: NativeCamera.msg(
            "the next frame took more than \(seconds) seconds",
            "oczekiwanie na kolejną klatkę przekroczyło \(seconds) s"))))
        }
      }
    }
  }

  func captureOutput(
    _ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer,
    from connection: AVCaptureConnection
  ) {
    guard let wait = waiting, !wait.done else { return }
    let presented = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
    guard CMTimeCompare(presented, wait.since) > 0 else { return }
    wait.done = true
    waiting = nil
    guard let buffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
      wait.completion(.failure(CameraFailure(message: NativeCamera.msg("the frame has no picture", "klatka nie zawiera obrazu"))))
      return
    }
    var image = CIImage(cvPixelBuffer: buffer)
    let side = max(image.extent.width, image.extent.height)
    if side > NativeCamera.maxSide {
      let scale = NativeCamera.maxSide / side
      image = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
    }
    guard
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let jpeg = context.jpegRepresentation(
        of: image, colorSpace: space,
        options: [kCGImageDestinationLossyCompressionQuality as CIImageRepresentationOption:
          NativeCamera.jpegQuality])
    else {
      wait.completion(.failure(CameraFailure(message: NativeCamera.msg("the picture could not be encoded", "nie udało się zakodować zdjęcia"))))
      return
    }
    wait.completion(.success(CameraShot(
      data: jpeg.base64EncodedString(), width: Int(image.extent.width.rounded()),
      height: Int(image.extent.height.rounded()))))
  }

  func stop() {
    if let wait = waiting, !wait.done {
      wait.done = true
      wait.completion(.failure(CameraFailure(message: NativeCamera.msg("the camera was closed", "aparat został zamknięty"))))
    }
    waiting = nil
    if session.isRunning { session.stopRunning() }
    session.beginConfiguration()
    session.inputs.forEach { session.removeInput($0) }
    session.outputs.forEach { session.removeOutput($0) }
    session.commitConfiguration()
    output = nil
    device = nil
    let layer = previewLayer
    previewLayer = nil
    DispatchQueue.main.async { layer?.removeFromSuperlayer() }
  }
}
