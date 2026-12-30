// The Windows functions the E2E calls, which Node has no other way to reach.
import ffi from "node:ffi";

const HANDLE = "pointer";
const POINTER = "pointer";

function library(name, functions) {
  const definitions = Object.fromEntries(
    Object.entries(functions).map(([key, [result, ...args]]) => [
      key,
      { return: result, arguments: args },
    ]),
  );
  return ffi.dlopen(name, definitions).functions;
}

export const kernel32 = library("kernel32.dll", {
  AssignProcessToJobObject: ["i32", HANDLE, HANDLE],
  CloseHandle: ["i32", HANDLE],
  CreateJobObjectW: [HANDLE, POINTER, POINTER],
  CreateProcessW: [
    "i32",
    POINTER,
    POINTER,
    POINTER,
    POINTER,
    "i32",
    "u32",
    POINTER,
    POINTER,
    POINTER,
    POINTER,
  ],
  CreateToolhelp32Snapshot: [HANDLE, "u32", "u32"],
  GetExitCodeProcess: ["i32", HANDLE, POINTER],
  GetLastError: ["u32"],
  GetProcessTimes: ["i32", HANDLE, POINTER, POINTER, POINTER, POINTER],
  GetStdHandle: [HANDLE, "i32"],
  K32GetProcessMemoryInfo: ["i32", HANDLE, POINTER, "u32"],
  OpenProcess: [HANDLE, "u32", "i32", "u32"],
  Process32FirstW: ["i32", HANDLE, POINTER],
  Process32NextW: ["i32", HANDLE, POINTER],
  ReadProcessMemory: ["i32", HANDLE, "u64", POINTER, "u64", POINTER],
  ResumeThread: ["u32", HANDLE],
  SetHandleInformation: ["i32", HANDLE, "u32", "u32"],
  SetInformationJobObject: ["i32", HANDLE, "i32", POINTER, "u32"],
  WaitForSingleObject: ["u32", HANDLE, "u32"],
});

export const user32 = library("user32.dll", {
  CreateDesktopW: [HANDLE, POINTER, POINTER, POINTER, "u32", "u32", POINTER],
  CreateWindowStationW: [HANDLE, POINTER, "u32", "u32", POINTER],
  FindWindowExW: [HANDLE, HANDLE, HANDLE, POINTER, POINTER],
  GetUserObjectInformationW: ["i32", HANDLE, "i32", POINTER, "u32", POINTER],
  GetWindowThreadProcessId: ["u32", HANDLE, POINTER],
  PostMessageW: ["i32", HANDLE, "u32", "u64", "i64"],
  SetProcessWindowStation: ["i32", HANDLE],
});

export const ntdll = library("ntdll.dll", {
  NtQueryInformationProcess: ["i32", HANDLE, "i32", POINTER, "u32", POINTER],
});

export const NULL = 0n;

/** The address of `buffer`, which the caller keeps for as long as Windows uses it. */
export function address(buffer) {
  return ffi.getRawPointer(buffer);
}

/** `text` as Windows takes strings. */
export function wide(text) {
  return Buffer.from(`${text}\0`, "utf16le");
}

/** `result`, or an error that names `call` where it says the call failed. */
export function check(call, result) {
  if (!result) throw new Error(`${call}: error ${kernel32.GetLastError()}`);
  return result;
}
