package main

import "C"
import "melody.invalid/native"

//export MelodyExchange
func MelodyExchange(input *C.char) *C.char {
	data := []byte(C.GoString(input))
	defer clear(data)
	reply := native.Run(data)
	defer clear(reply)
	return C.CString(string(reply))
}

//export MelodyResetConnections
func MelodyResetConnections() {
	native.ResetConnections()
}

func main() {}
