// Regenerate the two Unicode character tables on the macOS build host.
import Foundation
let letters = (0x3400...0x9fff).compactMap(UnicodeScalar.init).map{String($0)}
for name in ["Traditional-Simplified","Simplified-Traditional"] {
 let results=letters.joined(separator:" ").applyingTransform(StringTransform(name),reverse:false)!.components(separatedBy:" ")
 precondition(results.count==letters.count)
 for (a,b) in zip(letters,results) where a != b && b.count == 1 {print(a+b,terminator:"")}
 print()
}
