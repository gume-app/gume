import Foundation

/// A piece of what the engine said. What isn't there reads as its default,
/// because the engine leaves defaults out.
struct JSON {
    let raw: Any?

    init(_ raw: Any?) { self.raw = raw is NSNull ? nil : raw }

    init(parsing data: Data) { self.init(try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)) }

    subscript(_ key: String) -> JSON { JSON((raw as? [String: Any])?[key]) }

    var isThere: Bool { raw != nil }
    var object: [String: Any] { raw as? [String: Any] ?? [:] }
    var list: [JSON] { (raw as? [Any] ?? []).map(JSON.init) }
    var double: Double? { (raw as? NSNumber)?.doubleValue }
    var int: Int? { (raw as? NSNumber)?.intValue }
    var string: String? { raw as? String }
    var isOn: Bool { (raw as? NSNumber)?.boolValue ?? false }

    func double(_ fallback: Double) -> Double { double ?? fallback }
    func string(_ fallback: String) -> String { string ?? fallback }

    var pair: CGPoint? {
        let both = list
        guard both.count == 2, let x = both[0].double, let y = both[1].double else { return nil }
        return CGPoint(x: x, y: y)
    }

    /// The part at `path`, "color.brightness".
    func at(_ path: String) -> JSON { path.split(separator: ".").reduce(self) { $0[String($1)] } }
}

/// `patch("color.brightness", 0.2)` is `["color": ["brightness": 0.2]]`: the
/// engine merges it over what is there.
func patch(_ path: String, _ value: Any?) -> [String: Any] {
    let names = path.split(separator: ".").map(String.init)
    let inner: Any = names.dropFirst().reversed().reduce(value ?? NSNull()) { [$1: $0] }
    return [names[0]: inner]
}
