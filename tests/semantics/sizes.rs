use vero::check_source;

#[test]
fn collection_and_hosted_size_interfaces_use_native_int() {
    for source in [
        "fn length[T](values:ref List[T])->int{values.len()}",
        "fn inspect(data:ref Bytes,view:ByteView,text:TextView,owned:ref Text)->int{let bytes:int=data.len();let slice:int=view.len();let utf8:int=text.len();let scalars:int=text.count_scalars();let length:int=owned.len();let count:int=owned.count_scalars();bytes+slice+utf8+scalars+length+count}",
        "fn index(values:ref List[u8],data:ref Bytes,view:ByteView,index:int)->u8{let _=values[index];let _=data.at(index);view.at(index)}",
        "fn update(data:mut Bytes,index:int)->void{data.set(index,b'A')}",
        "fn slices(data:ref Bytes,view:ByteView,text:TextView,owned:ref Text,start:int,end:int)->void{let _=data.slice(start,end);let _=view.try_slice(start,end);let _=text.try_slice(start,end);let _=owned.try_slice(start,end)}",
        "import std.process\nfn io(index:int,limit:int)->Result[void,IoError]{let path=process.args().get(index).ok_or(IoError.Argument)?;let _=read_file(path.view(),limit)?;Ok(())}",
        "fn reserve(data:mut Bytes,additional:int)->Result[void,AllocationError]{data.reserve(additional)}",
        "fn offset(error:Utf8Error)->int{match error{Utf8Error.InvalidSequence(offset)=>{offset}}}",
    ] {
        check_source(&format!("import std.text\nimport std.alloc\nimport std.io.read_file\ntype Text=text.Text\ntype AllocationError=alloc.AllocationError\n{source}")).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for source in [
        "fn wrong(data:ref Bytes)->u64{data.len()}",
        "fn wrong(data:ref Bytes)->i64{data.len()}",
        "fn wrong(data:ref Bytes)->void{let _=print_u64(data.len())}",
        "fn wrong(data:ref Bytes,index:u64)->u8{data.at(index)}",
        "fn wrong(data:ref List[u8],index:u64)->u8{data[index]}",
        "fn wrong(data:mut Bytes,index:u64)->void{data.set(index,0)}",
        "fn wrong(data:ByteView,start:u64)->void{let _=data.slice(start,start)}",
        "import std.process\nfn wrong(index:u64)->void{let _=process.args().get(index)}",
        "fn wrong(limit:u64)->void{let _=read_file(b\"missing\",limit)}",
        "fn wrong(data:mut Bytes,additional:u64)->void{let _=data.reserve(additional)}",
    ] {
        let error = check_source(&format!(
            "import std.alloc\nimport std.io.read_file\n{source}"
        ))
        .err()
        .unwrap_or_else(|| panic!("accepted fixed-width size: {source}"));
        assert_eq!(error.code, "T001", "{source}\n{error:?}");
    }
}

#[test]
fn native_signed_size_intermediates_and_error_offsets_compose_without_casts() {
    let directory = crate::support::Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/sizes/native_signed_size_intermediates_and_error_offsets_compose_without_casts.vro"),
        "native-sizes",
    );
    crate::support::expect(
        &std::process::Command::new(binary).output().unwrap(),
        0,
        b"0\n-1\n1\n1\n1\n",
        b"",
    );
}
