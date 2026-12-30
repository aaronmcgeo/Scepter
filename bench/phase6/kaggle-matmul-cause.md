# Products of matrices on Kaggle's Xeon, version 0.5.0 (2026-12-29)

What [kaggle-phase6.ipynb](kaggle-phase6.ipynb) measured there, in 12 minutes. Medians with the fastest and the slowest run in brackets; "of the peak": 174 GFLOP/s, which `scepter tune` measured.

- **The machine:** Intel Xeon at 2.20 GHz, model 79 (Broadwell), 2 cores with 2 threads each, 32 KB L1 and 256 KB L2 for each core, 55 MB L3. AVX2 and FMA, **no AVX-512**.
- **PyTorch** 2.11.0+cpu with oneMKL 2024.2, on AVX2. By itself it uses 2 threads; here it was also told to use 1 and 4.
- **Scepter** 0.5.0 took blocks of 384 x (2 x 32) from the sizes of the caches; `scepter tune` changed nothing.

## How many threads?

Milliseconds for one product of two matrices with that many rows and columns.

| | 64 | 128 | 256 | 384 | 512 | 768 | 1024 | 2048 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scepter, 1 thread | 0.00955 | 0.0642 | 0.466 | 1.58 | 4.02 | 14.2 | 33.9 | 266 |
| PyTorch, 1 thread | 0.0154 | 0.068 | 0.453 | 1.60 | 3.63 | 11.9 | 28.5 | 221 |
| Scepter, 2 threads | 0.0101 | 0.0452 | 0.256 | 0.895 | 2.19 | 7.10 | 16.7 | 129 |
| PyTorch, 2 threads | 0.0206 | 0.0649 | 0.451 | 1.49 | 1.98 | 6.69 | 14.8 | 113 |
| Scepter, 4 threads | 0.0110 | 0.0401 | 0.245 | 0.781 | 1.97 | 6.19 | 14.7 | 118 |
| PyTorch, 4 threads | 0.0181 | 0.0405 | 0.241 | 0.790 | 1.82 | 6.16 | 14.5 | 110 |
| Scepter, 4 threads, tuned | 0.0110 | 0.0401 | 0.245 | 0.789 | 1.99 | 6.22 | 14.8 | 118 |
| Scepter, 2 threads, one on each core | 0.0101 | 0.0455 | 0.257 | 0.868 | 2.15 | 6.98 | 16.8 | 133 |
| PyTorch, 2 threads, one on each core | 0.0159 | 0.0409 | 0.237 | 0.842 | 1.96 | 6.64 | 14.7 | 113 |

Of the peak, 4 threads: Scepter 27, 60, 79, 83, 78, 84, 84, 84%; PyTorch 17, 59, 80, 82, 85, 84, 85, 90%.

## How deep are the blocks?

| | 256 | 512 | 1024 | | 256 | 512 | 1024 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **2 threads**, as it is (384) | 0.265 | 2.27 | 17.8 | **4 threads**, as it is (384) | 0.247 | 2.03 | 15.0 |
| 96 | 0.315 | 2.39 | 20.8 | 96 | 0.272 | 2.10 | 16.8 |
| 128 | 0.280 | 2.29 | 20.1 | 128 | 0.255 | 2.09 | 16.3 |
| 192 | 0.280 | 2.28 | 18.7 | 192 | 0.255 | 2.09 | 15.5 |
| 256 | 0.261 | 2.31 | 17.4 | 256 | 0.247 | 2.05 | 15.3 |
| 320 | 0.260 | 2.30 | 17.2 | 320 | 0.247 | 2.05 | 15.3 |
| 384 | 0.264 | 2.26 | 17.7 | 384 | 0.247 | 2.02 | 14.9 |
| 512 | 0.262 | 2.27 | 17.4 | 512 | 0.245 | 1.94 | 14.6 |

## How large are the tasks?

Strips of 6 rows x columns; as it is: 2 x 32.

| | 256 | 512 | 1024 | | 256 | 512 | 1024 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **2 threads**, as it is | 0.263 | 2.29 | 17.6 | **4 threads**, as it is | 0.246 | 2.05 | 15.0 |
| 1 x 96 | 0.263 | 2.42 | 17.4 | 1 x 96 | 0.241 | 1.98 | 15.1 |
| 2 x 48 | 0.259 | 2.25 | 17.0 | 2 x 48 | 0.243 | 2.01 | 14.9 |
| 2 x 96 | 0.256 | 2.33 | 17.4 | 2 x 96 | 0.242 | 1.91 | 15.1 |
| 4 x 48 | 0.254 | 2.16 | 16.3 | 4 x 48 | 0.241 | 1.93 | 15.4 |
| 4 x 96 | 0.253 | 2.16 | 16.5 | 4 x 96 | 0.240 | 1.91 | 15.7 |
| 4 x 192 | 0.265 | 2.16 | 16.4 | 4 x 192 | 0.254 | 1.90 | 15.0 |
| 8 x 96 | 0.254 | 2.07 | 17.2 | 8 x 96 | 0.238 | 1.90 | 15.9 |
| 8 x 192 | 0.252 | 2.07 | 16.8 | 8 x 192 | 0.290 | 1.91 | 15.4 |
| 16 x 512 | 0.295 | 2.28 | 18.0 | 16 x 512 | 0.332 | 2.69 | 16.8 |
