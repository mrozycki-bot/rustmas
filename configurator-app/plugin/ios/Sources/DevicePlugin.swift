import SwiftRs
import Tauri
import UIKit
import WebKit

class OnOff: Decodable {
  let on: Bool
}

/// Functions which the web view cannot do. The Rust side of the app calls them.
class DevicePlugin: Plugin {
  /// The system asks for the local network permission by itself, on first use (the text is
  /// NSLocalNetworkUsageDescription), so there is nothing to request.
  @objc public func requestLocalNetwork(_ invoke: Invoke) throws {
    invoke.resolve(["granted": true])
  }

  @objc public func keepScreenOn(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(OnOff.self)
    DispatchQueue.main.async {
      UIApplication.shared.isIdleTimerDisabled = args.on
      invoke.resolve()
    }
  }

  /// Locks the screen to the orientation it has now, which iOS only does by telling the view
  /// controller what it supports.
  @objc public func lockOrientation(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(OnOff.self)
    DispatchQueue.main.async {
      OrientationLock.shared.lock(args.on)
      invoke.resolve()
    }
  }
}

/// Which orientations the app supports at the moment. `DeviceAppDelegate`-free: the app
/// delegate of a Tauri app can ask this, and so can the view controller.
final class OrientationLock {
  static let shared = OrientationLock()
  private(set) var mask: UIInterfaceOrientationMask = .all

  func lock(_ on: Bool) {
    if on {
      switch UIDevice.current.orientation {
      case .landscapeLeft: mask = .landscapeRight
      case .landscapeRight: mask = .landscapeLeft
      case .portraitUpsideDown: mask = .portraitUpsideDown
      default: mask = .portrait
      }
    } else {
      mask = .all
    }
    if #available(iOS 16.0, *) {
      let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
      scene?.keyWindow?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
    } else {
      UIViewController.attemptRotationToDeviceOrientation()
    }
  }
}

@_cdecl("init_plugin_rustmas_device")
public func initPlugin() -> Plugin {
  return DevicePlugin()
}
