# When something does not work

First: `scepter doctor`. It looks at everything that Scepter needs, builds a small program, and says how to correct what is wrong.

What an error means: `scepter explain E0401`, or [errors.md](errors.md). What people often write who come from Python or C: [mistakes.md](mistakes.md).

## A virus scanner blocks or deletes what I build

Every program that you build is new, so no scanner has seen it before, and some take that for a danger. Scepter says so when a program disappears or may not start.
It is a false alarm.

- Exclude the folder of finished builds (`scepter cache info` says where it is): *Windows Security > Virus & threat protection > Manage settings > Exclusions > Add an exclusion > Folder*.
- Report it, so that it is corrected for everybody: <https://www.microsoft.com/wdsi/filesubmission>.
- *Smart App Control* of Windows 11 allows only programs that somebody has signed. While it is on, no compiler can make programs that start on this computer. It is in *Windows Security >
  App & browser control*.

Programs that you give to others are not signed either, so Windows warns them once (*More info > Run anyway*).

## The window closes at once

It does not when a program was started by a double click: it waits for Enter. If you do not want that, set `SCEPTER_PAUSE=0`. `SCEPTER_PAUSE=1` waits also when something else has opened the window.

## Nothing is printed until the program ends

To a terminal, every line appears at once. Into a file or another program (`scepter run a.scep > log.txt`), output is written 64 KB at a time, and at the end. `std.io.write` writes at once everywhere.

## Umlauts and other letters look wrong

Scepter writes UTF-8, and switches the console of Windows to it while the program runs. In a file, open it as UTF-8. Windows PowerShell 5.1 reads the output of programs in the old code page of the country when it goes through
a pipe or `>`: run `[Console]::OutputEncoding = [Text.Encoding]::UTF8` before, or use PowerShell 7.

A source file has to be UTF-8. `>` of Windows PowerShell writes UTF-16; save the file as UTF-8 in your editor.

## Files in OneDrive

- A file that is only in the cloud cannot be read without internet. Right click in the Explorer: *Always keep on this device*.
- OneDrive may hold a file for a moment after it was written. Builds are not affected: they are in the folder of the cache, never next to your program.

## Long paths

Scepter reads and writes paths of any length, also in your programs. The Explorer and some other programs stop at 260 characters.

## The program has crashed (E0513)

With `--unchecked`: run it without that, and it says what is wrong and where. Otherwise it is a mistake in Scepter. Please [report it](https://github.com/aaronmcgeo/Scepter/issues) with the program and what
`scepter doctor` says.

## Language models

- **It is very slow:** the model does not fit into memory. The chat says so at the start. Close other programs, take a smaller model (Q4_K_M instead of Q8_0), or a shorter context (`--ctx 1024`).
- **"The file is damaged":** the download was probably interrupted. `python tools/download_models.py` goes on where it stopped, and compares the checksum.

## It uses too few or too many threads

Programs use as many threads as there are processors for them. The limits of a container (`docker run --cpus 2`), of `taskset` and of a job of Windows count. `SCEPTER_THREADS=4` sets another number.

## Two versions

The extension of VS Code and the compiler belong together when the first two numbers of their versions are the same; the extension says so when they are not, and `scepter doctor` too. Finished builds of another
version are never used, and what `scepter tune` has measured is measured again.
