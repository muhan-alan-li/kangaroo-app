import CryptoKit
import Foundation

// Verify the exact bytes Sparkle will download against the key in Info.plist.
guard CommandLine.arguments.count == 4,
      let key = Data(base64Encoded: CommandLine.arguments[2]),
      let signature = Data(base64Encoded: CommandLine.arguments[3]) else {
    fatalError("Invalid public key or archive signature")
}
let publicKey = try Curve25519.Signing.PublicKey(rawRepresentation: key)
let archive = try Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]), options: .mappedIfSafe)
guard publicKey.isValidSignature(signature, for: archive) else {
    fatalError("Archive signature does not match the configured public key")
}
