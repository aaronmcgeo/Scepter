# Scepter called from Python

2026-12-28, scepter 0.6.0-rc.1, Python 3.12.10, NumPy 2.5.5, Intel64 Family 6 Model 154 Stepping 4, GenuineIntel, 40 runs of each (5 of what takes longer than half a second), taking turns.
`python bench/phase6/python_modules.py --runs 40`.

## Mandelbrot set, 300 x 200 points, at most 100 steps

| | median | min to max | against Python |
| --- | --- | --- | --- |
| Python | 295.3 ms | 227.9 ms to 314.8 ms | 1 times |
| NumPy | 35.1 ms | 23.0 ms to 41.0 ms | 8.41 times |
| Scepter, one thread | 12.6 ms | 7.4 ms to 14.9 ms | 23.4 times |
| Scepter, `par for` | 6.5 ms | 5.0 ms to 7.4 ms | 45.8 times |

## Distances between 300 points with 8 coordinates

| | median | min to max | against Python |
| --- | --- | --- | --- |
| Python | 94.2 ms | 69.1 ms to 121.8 ms | 1 times |
| NumPy, f32 | 1.2 ms | 0.8 ms to 2.7 ms | 79.9 times |
| Scepter, the same loops over lists | 12.5 ms | 6.6 ms to 15.3 ms | 7.53 times |
| Scepter, tensors, f32 | 0.3 ms | 0.2 ms to 0.4 ms | 319 times |

## One call

| | median |
| --- | --- |
| a function of Python with two numbers | 50 ns |
| `nothing()` of Scepter | 335 ns |
| `add(1, 2)` of Scepter | 430 ns |
| `distances_of(x)` of a 2 x 2 array in Scepter | 9951 ns |
| the same in NumPy | 13411 ns |
