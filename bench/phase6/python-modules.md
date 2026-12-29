# Scepter called from Python

2026-12-28, scepter 0.6.0-rc.1, Python 3.12.10, NumPy 2.5.5, Intel64 Family 6 Model 154 Stepping 4, GenuineIntel, 40 runs of each (5 of what takes longer than half a second), taking turns.
`python bench/phase6/python_modules.py --runs 40`.

## Mandelbrot set, 300 x 200 points, at most 100 steps

| | median | min to max | against Python |
| --- | --- | --- | --- |
| Python | 253.8 ms | 162.1 ms to 283.4 ms | 1 times |
| NumPy | 31.1 ms | 19.5 ms to 39.4 ms | 8.17 times |
| Scepter, one thread | 11.6 ms | 7.2 ms to 12.2 ms | 21.9 times |
| Scepter, `par for` | 6.1 ms | 3.9 ms to 7.6 ms | 41.7 times |

## Distances between 300 points with 8 coordinates

| | median | min to max | against Python |
| --- | --- | --- | --- |
| Python | 78.7 ms | 55.8 ms to 89.5 ms | 1 times |
| NumPy, f32 | 0.9 ms | 0.7 ms to 1.2 ms | 85.7 times |
| Scepter, the same loops over lists | 10.6 ms | 6.0 ms to 13.8 ms | 7.44 times |
| Scepter, tensors, f32 | 0.3 ms | 0.1 ms to 0.3 ms | 281 times |

## One call

| | median |
| --- | --- |
| a function of Python with two numbers | 47 ns |
| `nothing()` of Scepter | 190 ns |
| `add(1, 2)` of Scepter | 415 ns |
| `distances_of(x)` of a 2 x 2 array in Scepter | 7956 ns |
| the same in NumPy | 11280 ns |
