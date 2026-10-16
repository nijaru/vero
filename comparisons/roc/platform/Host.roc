Host := [].{
	arg_len! : U64 => U64
	arg_byte! : U64, U64 => U8
	open! : U64 => I32
	read! : I32 => I32
	close! : I32 => I32
	duplicate! : I32 => I32
	write! : I32, U8 => U8
}
