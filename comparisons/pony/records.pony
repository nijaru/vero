class val Span
  let start: USize
  let equals: USize
  let finish: USize
  new val create(s: USize, e: USize, f: USize) =>
    start = s; equals = e; finish = f

class val ParseFault
  let reason: String
  let offset: USize
  new val create(r: String, o: USize) => reason = r; offset = o
  fun string(): String => reason + " at " + offset.string() + "\n"

primitive Parse
  fun apply(bytes: Array[U8]): (Index | ParseFault) ? =>
    let rows: Array[Span] = Array[Span]
    var start: USize = 0
    var eq: USize = -1
    for i in bytes.keys() do
      let b = bytes(i)?
      if b == 10 then
        if eq == USize.max_value() then return ParseFault("missing equals", start) end
        rows.push(Span(start, eq, i)); start = i + 1; eq = -1
      elseif eq == USize.max_value() then
        if (b == 61) and (i > start) then eq = i
        elseif not _key(b) then return ParseFault("invalid byte", i) end
      elseif (b < 32) or (b > 126) then
        return ParseFault("invalid byte", i)
      end
    end
    if start != bytes.size() then return ParseFault("missing newline", bytes.size()) end
    Index(bytes, rows)

  fun _key(b: U8): Bool =>
    ((b >= 65) and (b <= 90)) or ((b >= 97) and (b <= 122)) or
      ((b >= 48) and (b <= 57)) or (b == 95)

class Index
  let _bytes: Array[U8]
  let rows: Array[Span]
  var _live: Bool = true
  new create(bytes: Array[U8], spans: Array[Span]) => _bytes = bytes; rows = spans

  fun key(span: Span): String iso^ ? => _slice(span.start, span.equals)?
  fun value(span: Span): String iso^ ? => _slice(span.equals + 1, span.finish)?
  fun _slice(first: USize, last: USize): String iso^ ? =>
    if not _live then error end
    let text = recover String(last - first) end
    var i = first
    while i < last do text.push(_bytes(i)?); i = i + 1 end
    consume text

  fun find(key': String): (Span | None) ? =>
    if not _live then error end
    for span in rows.values() do
      if (span.equals - span.start) != key'.size() then continue end
      var i: USize = 0
      while (i < key'.size()) and (_bytes(span.start + i)? == key'(i)?) do i = i + 1 end
      if i == key'.size() then return span end
    end
    None

  fun ref recover_bytes(): Array[U8] ? =>
    if not _live then error end
    _live = false
    rows.clear()
    _bytes

primitive Records
  fun run(command: String, bytes: Array[U8], key': String): (I32, String) ? =>
    let index = match Parse(bytes)?
    | let fault: ParseFault => return (2, fault.string())
    | let parsed: Index => parsed
    end
    let text = String
    if command == "records" then
      text.append(index.rows.size().string()); text.push(10)
      for span in index.rows.values() do text.append(index.key(span)?); text.push(10) end
    else
      let key = if command == "recover" then "a" else key' end
      match index.find(key)?
      | let span: Span => text.append(index.value(span)?); text.push(10)
      | None => return (3, "")
      end
      if command == "recover" then
        let original = index.recover_bytes()?
        original(2)? = 110
        let again = match Parse(original)?
        | let fault: ParseFault => return (2, fault.string())
        | let parsed: Index => parsed
        end
        match again.find("a")?
        | let span: Span => text.append(again.value(span)?); text.push(10)
        else error
        end
      end
    end
    (0, text.clone())
