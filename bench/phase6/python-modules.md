# Scepter called from Python

2026-12-29, scepter 0.6.0-rc.1, Python 3.12.10, NumPy 2.5.5, Intel64 Family 6 Model 154 Stepping 4, GenuineIntel, 15 runs of each (5 of what takes longer than half a second), taking turns.
`python bench/phase6/python_modules.py --runs 15`.

## Mandelbrot set, 300 x 200 points, at most 100 steps

| | median | min to max | against Python |
| --- | --- | --- | --- |
| Python | 165.2 ms | 162.0 ms to 176.3 ms | 1 times |
| NumPy | 24.5 ms | 23.1 ms to 29.8 ms | 6.75 times |
| Scepter, one thread | 8.0 ms | 7.5 ms to 9.9 ms | 20.8 times |
| Scepter, `par for` | 5.3 ms | 5.0 ms to 7.3 ms | 31.4 times |

## Distances between 300 points with 8 coordinates

| | median | min to max | against Python |
| --- | --- | --- | --- |
| Python | 61.5 ms | 58.4 ms to 67.8 ms | 1 times |
| NumPy, f32 | 1.2 ms | 0.9 ms to 34.4 ms | 50.9 times |
| Scepter, the same loops over lists | 7.8 ms | 7.1 ms to 9.4 ms | 7.89 times |
| Scepter, tensors, f32 | 0.4 ms | 0.3 ms to 0.7 ms | 164 times |

## One call

| | median |
| --- | --- |
| a function of Python with two numbers | 24 ns |
| `nothing()` of Scepter | 46 ns |
| `add(1, 2)` of Scepter | 81 ns |
| `distances_of(x)` of a 2 x 2 array in Scepter | 3998 ns |
| the same in NumPy | 6658 ns |
