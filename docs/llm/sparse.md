# Computing only a part of the network

Two kinds of models do not need all of their weights for every token. Scepter recognizes both when it opens a file, and there is nothing to
switch on:

- **Silent neurons.** In a few models most neurons of the feed-forward part are exactly zero for most tokens. Their weights are not read.
- **Mixture of experts.** The model has several feed-forward parts, and a small router picks some of them for each token.

Both answer as if everything was computed. What is left out would have been multiplied with zero.

## Silent neurons

A feed-forward part computes `down @ (act(gate @ x) * (up @ x))`. With the usual activation (SiLU) every neuron adds a little. With ReLU, a
neuron whose gate is negative adds nothing, and some models were trained so that this happens as often as possible. Here it is
[ProSparse-MiniCPM-1B](https://huggingface.co/SparseLLM/ProSparse-MiniCPM-1B-sft) ([paper](https://arxiv.org/abs/2402.13516)), in which
everything below 0.03 counts as zero.

```sh
python tools/download_models.py prosparse-1b
python tools/llm_sparse.py convert
scepter run --release examples/llm/chat.scep -- --model ../scepter-models/prosparse-1b-gguf/ProSparse-MiniCPM-1B-Q4_K_M.gguf
```

1. `gate @ x` is computed for all neurons.
2. For those that are active, one row of `up` is multiplied with `x`, and one column of `down` is added to the result.

A column of `down` is spread over the whole matrix in the file. So the matrix is turned round when the model is opened: then a neuron is one
row, whose numbers are next to each other. That takes 1.4 s and needs 330 MB of memory. Quantized weights are rounded to 8 bits
once more in this step.

How many are active differs from layer to layer and from text to text (`python tools/llm_sparse.py active`, 4,096 tokens of each, every fourth layer):

| Layer | Wikipedia | Python code |
| --- | --- | --- |
| 0 | 11.2% | 10.1% |
| 4 | 40.8% | 40.3% |
| 8 | 16.0% | 14.6% |
| 12 | 8.9% | 7.1% |
| 16 | 7.4% | 5.6% |
| 20 | 8.4% | 6.9% |
| 24 | 13.5% | 12.8% |
| 28 | 19.6% | 18.5% |
| 32 | 23.7% | 23.2% |
| 36 | 23.1% | 20.7% |
| 40 | 15.7% | 12.7% |
| 44 | 9.9% | 9.0% |
| 48 | 11.0% | 7.2% |
| **all** | **17.5%** | **15.8%** |

### Speed

i3-1215U, 4 threads, 10 prompts of 12 to 33 tokens, 64 tokens after each, 5 turns in random order (`python tools/llm_sparse.py speed`, 2026-12-25). Median and
range of the 50 answers:

| | writing, tokens/s | reading, tokens/s | active neurons |
| --- | --- | --- | --- |
| ProSparse Q8_0, all neurons | 12.1 (10.7 to 13.2) | 77.4 (50.3 to 107.3) | all |
| ProSparse Q8_0, the active ones | 17.3 (14.0 to 20.0) | 78.6 (48.5 to 113.1) | 16% |
| ProSparse Q4_K_M, all neurons | 20.0 (17.9 to 21.9) | 73.3 (49.1 to 96.8) | all |
| ProSparse Q4_K_M, the active ones | 26.5 (23.8 to 30.5) | 80.5 (54.4 to 110.0) | 15% |
| ProSparse Q4_K_M, the active ones, not sorted | 26.1 (23.2 to 29.5) | 80.3 (63.8 to 126.3) | 16% |

- Writing becomes 1.3 to 1.4 times as fast. The gate, the attention and the table of all words still have to be read, so it cannot be five times.
- Reading short prompts becomes only a little faster: there the weights are in the cache already, and all neurons at once are quick to compute.

### Is it still the same model?

`python tools/llm_sparse.py quality`: the perplexity on 10,240 tokens of WikiText-2 (lower is better), and how many of 50 answers are the same,
when all neurons are computed and when only the active ones are.

| Format | perplexity, all neurons | only active ones | difference | same 48 tokens |
| --- | --- | --- | --- | --- |
| BF16 | 11.3092 | 11.3102 | +0.01% | 49 of 50 |
| Q8_0 | 11.3255 | 11.3289 | +0.03% | 22 of 50 |
| Q4_K_M | 11.7245 | 11.7182 | -0.05% | 29 of 50 |

The perplexity stays within 0.05%, so the text is as good. With quantized weights the turned matrix is rounded once more, and about half of the answers
take another word somewhere. With bf16 both ways use the same weights and only add them up in another order; one answer still changed, because of the
border described below.

Against PyTorch, with bf16: the same 48 tokens after 50 of 50 prompts, and after 49 when all neurons are computed. The logits differ by up to 0.8, with and without skipping, because the model has a hard
border: a gate of 0.0300001 counts and 0.0299999 does not, so rounding in the seventh digit can switch a neuron. With the border at 0, where such a
neuron adds nearly nothing, no logit is more than 0.0004 from PyTorch (`python tools/llm_sparse.py edge`).

### The neurons that are needed often stand together, which brings little

The order of the neurons in a layer means nothing, so `convert` sorts them: those that were active most often in a sample of text (documents
of this repository) come first. Then the rows that are needed are often next to each other. The table above has a row for the file without that: the difference
is 1 to 2%, not more than two runs of the same file differ.

### A predictor was tried, and is not used

Published systems let a small model guess which neurons will be active, so that not even `gate` has to be read. For this model that does not
work well enough. Measured with a linear predictor with 128 numbers in its middle, the best one for 3,072 tokens of documentation, on
Wikipedia, for every sixth layer:

| Layer | active neurons | of these, found | neurons that would be computed |
| --- | --- | --- | --- |
| 0 | 11% | 97% | 19% |
| 6 | 22% | 95% | 32% |
| 12 | 8% | 94% | 41% |
| 18 | 9% | 89% | 31% |
| 24 | 12% | 92% | 38% |
| 30 | 19% | 94% | 50% |
| 36 | 21% | 96% | 53% |
| 42 | 10% | 91% | 42% |
| 48 | 11% | 88% | 44% |

It would miss about one of fourteen active neurons and still compute 1.5 to 5 times as many as there are. The exact way misses none.

## Mixture of experts

Tested with [Granite 3.1 1B-A400M](https://huggingface.co/ibm-granite/granite-3.1-1b-a400m-instruct): 32 experts in each layer, 8 of them for each
token. Files from Hugging Face work as they are.

```sh
python tools/download_models.py granite-1b-a400m-gguf
scepter run --release examples/llm/chat.scep -- --model ../scepter-models/granite-1b-a400m-gguf/granite-3.1-1b-a400m-instruct-Q4_K_M.gguf
```

1. The router gives each expert a number, and the 8 highest are chosen. Their shares are the softmax of these 8 numbers.
2. The tokens of a prompt are sorted by expert, so that the weights of an expert are read once for all of its tokens.
3. The experts that nobody chose are not touched. The file is mapped into memory, so nothing has to be loaded or moved for that.

### Speed

Same laptop, same day, prompts of 65 to 82 tokens. First what choosing saves; nobody would run the model with all experts:

| | writing, tokens/s | reading, tokens/s |
| --- | --- | --- |
| Granite Q4_K_M, all 32 experts | 20.2 (13.6 to 22.3) | 94.2 (76.9 to 109.8) | 
| Granite Q4_K_M, the 8 chosen ones | 59.2 (47.1 to 66.9) | 248 (204 to 311) | 

With 8 of 32 experts a token reads 0.27 GB instead of 0.82. That is as much as a dense model with 430 million weights, and those are the
only ones that are computed.

Against llama.cpp with the same file, 15 timed runs each (the builds are described in [speed.md](speed.md)):

| Engine | writing, tokens/s | GB/s | of the memory |
| --- | --- | --- | --- |
| Scepter, q4 | 60.3 (54.4 to 65.9) | 16.4 | 77% |
| llama.cpp, native, q4 | 64.3 (56.6 to 65.3) | 17.4 | 82% |
| llama.cpp, official, q4 | 62.4 (48.8 to 64.0) | 16.9 | 80% |

| Engine | reading 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- |
| Scepter, q4 | 386 (56 to 397), 69% | 464 (254 to 530), 82% | 362 (250 to 379), 64% |
| llama.cpp, native, q4 | 175 (120 to 178), 31% | 161 (135 to 181), 29% | 144 (136 to 148), 26% |
| llama.cpp, official, q4 | 187 (43 to 190), 33% | 177 (153 to 207), 31% | 156 (142 to 158), 28% |

- **Reading: 2.1 to 2.6 times as fast** as the better build of llama.cpp.
- **Writing: 6% slower** than the native build, 3% slower than the official one.

Against PyTorch, in bf16: the same 48 tokens after 50 of 50 prompts, and no logit is more than 0.0004 apart.

## Together with guesses

Up to 8 tokens at once give exactly the same bits as one after the other, in both kinds of models. So
[guessing ahead](speculative.md) does not change the text here either.

## Tests

- `python tasks.py llm-test --only small`: both kernels with weights of all ten formats, against the same written with plain operations.
- `--only tiny`: very small models with random weights against NumPy.
- `--only model`: 50 prompts and all logits of 20 of them against `transformers`, for both models in bf16.
- `python tasks.py tune-test`: 8 rows at once are the same bits as one, for every kind of processor.
- `python tools/llm_sparse.py active`, `quality` and `speed` make the tables of this page.
