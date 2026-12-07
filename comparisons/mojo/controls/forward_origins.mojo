def pick(left: Bool, ref a: String, ref b: String) -> ref[a, b] String:
    return a if left else b


def forward(left: Bool, ref a: String, ref b: String) -> ref[a, b] String:
    return pick(left, a, b)


def main():
    var a = String("left")
    var b = String("right")
    ref selected = forward(False, a, b)
    selected += "!"
    print(a, b)
