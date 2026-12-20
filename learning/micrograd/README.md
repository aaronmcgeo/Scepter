# micrograd

**Goal:** a scalar autograd engine (the idea behind PyTorch's `.backward()`), then a tiny neural
net on top of it that actually learns. This is the seed of Scepter's `grad`.

- **Study guide:** Module 4. **Video:** Andrej Karpathy, "The spelled-out intro to neural networks
  and backpropagation: building micrograd". Build yours first, then watch and compare.
- **You write:** `micrograd/engine.py` (`Value`) first, then `micrograd/nn.py`.
- **Run the tests:** `.venv\Scripts\python.exe -m pytest learning/micrograd`
  - `test_engine.py` checks every operation's gradient against a numerical estimate.
  - `test_nn.py` ends with a training run that must fit `y = 2x + 1`.

**Done when:** every test passes, with none skipped, including the training test.
