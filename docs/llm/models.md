# Models

Written by `python tools/download_models.py --docs`, which also fetches them. They are
kept outside of the repository, in `scepter-models` next to it or in `SCEPTER_MODELS`.
Scepter contains and redistributes none of them: each comes from its own page, under
its own license.

| Model | Used for | From | License |
| --- | --- | --- | --- |
| `smollm2-135m` | the first tests, and CI | [HuggingFaceTB/SmolLM2-135M-Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct/tree/12fd25f773) | Apache-2.0 |
| `smollm2-135m-gguf` | the first tests, and CI | [bartowski/SmolLM2-135M-Instruct-GGUF](https://huggingface.co/bartowski/SmolLM2-135M-Instruct-GGUF/tree/09816acd5d) | Apache-2.0 |
| `qwen2.5-0.5b` | small | [Qwen/Qwen2.5-0.5B-Instruct](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/tree/7ae557604a) | Apache-2.0 |
| `qwen2.5-0.5b-gguf` | small | [Qwen/Qwen2.5-0.5B-Instruct-GGUF](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/tree/9217f5db79) | Apache-2.0 |
| `llama-3.2-1b` | the tokenizer and configuration of the main target | [unsloth/Llama-3.2-1B-Instruct](https://huggingface.co/unsloth/Llama-3.2-1B-Instruct/tree/5a8abab4a5) | Llama 3.2 Community License |
| `llama-3.2-1b-gguf` | the main target | [bartowski/Llama-3.2-1B-Instruct-GGUF](https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF/tree/067b946cf0) | Llama 3.2 Community License |
| `llama-3.2-3b-gguf` | as large as 8 GB of memory allow | [bartowski/Llama-3.2-3B-Instruct-GGUF](https://huggingface.co/bartowski/Llama-3.2-3B-Instruct-GGUF/tree/5ab33fa94d) | Llama 3.2 Community License |
| `smollm2-360m-gguf` | guessing ahead: checks what the 135M model guesses | [bartowski/SmolLM2-360M-Instruct-GGUF](https://huggingface.co/bartowski/SmolLM2-360M-Instruct-GGUF/tree/7be6f65f1d) | Apache-2.0 |
| `smollm2-1.7b-gguf` | the same | [bartowski/SmolLM2-1.7B-Instruct-GGUF](https://huggingface.co/bartowski/SmolLM2-1.7B-Instruct-GGUF/tree/1f03464768) | Apache-2.0 |
| `qwen2.5-1.5b-gguf` | guessing ahead: checks what the 0.5B model guesses | [Qwen/Qwen2.5-1.5B-Instruct-GGUF](https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/tree/91cad51170) | Apache-2.0 |
| `prosparse-1b` | sparse: 88% of the neurons are silent (tools/llm_sparse.py turns it into a GGUF file) | [SparseLLM/ProSparse-MiniCPM-1B-sft](https://huggingface.co/SparseLLM/ProSparse-MiniCPM-1B-sft/tree/b5eda1f721) | Apache-2.0 |
| `granite-1b-a400m` | mixture of experts: the reference | [ibm-granite/granite-3.1-1b-a400m-instruct](https://huggingface.co/ibm-granite/granite-3.1-1b-a400m-instruct/tree/0da7a48b02) | Apache-2.0 |
| `granite-1b-a400m-gguf` | mixture of experts: 8 of 32 for every token | [bartowski/granite-3.1-1b-a400m-instruct-GGUF](https://huggingface.co/bartowski/granite-3.1-1b-a400m-instruct-GGUF/tree/940d2e1f9f) | Apache-2.0 |

| File | Bytes | SHA-256 |
| --- | --- | --- |
| `smollm2-135m/model.safetensors` | 269,060,552 | `5af571cbf074e6d21a03528d2330792e532ca608f24ac70a143f6b369968ab8c` |
| `smollm2-135m/config.json` | 861 | `8eb740e8bbe4cff95ea7b4588d17a2432deb16e8075bc5828ff7ba9be94d982a` |
| `smollm2-135m/generation_config.json` | 132 | `87b916edaaab66b3899b9d0dd0752727dff6666686da0504d89ae0a6e055a013` |
| `smollm2-135m/tokenizer.json` | 2,104,556 | `9ca9acddb6525a194ec8ac7a87f24fbba7232a9a15ffa1af0c1224fcd888e47c` |
| `smollm2-135m/tokenizer_config.json` | 3,764 | `4ec77d44f62efeb38d7e044a1db318f6a939438425312dfa333b8382dbad98df` |
| `smollm2-135m-gguf/SmolLM2-135M-Instruct-Q8_0.gguf` | 144,811,360 | `5a1395716f7913741cc51d98581b9b1228d80987a9f7d3664106742eb06bba83` |
| `smollm2-135m-gguf/SmolLM2-135M-Instruct-Q4_0.gguf` | 91,893,088 | `bcc3af2849ad6095af57e9b5cd43775256efdc66e306acb529172f92d0c04b03` |
| `smollm2-135m-gguf/SmolLM2-135M-Instruct-Q4_K_M.gguf` | 105,454,432 | `2e8040ceae7815abe0dcb3540b9995eaa1fa0d2ca9e797d0a635ae4433c68c2d` |
| `qwen2.5-0.5b/model.safetensors` | 988,097,824 | `fdf756fa7fcbe7404d5c60e26bff1a0c8b8aa1f72ced49e7dd0210fe288fb7fe` |
| `qwen2.5-0.5b/config.json` | 659 | `18e18afcaccafade98daf13a54092927904649e1dd4eba8299ab717d5d94ff45` |
| `qwen2.5-0.5b/generation_config.json` | 242 | `e558847a8b4402616f1273797b015104dc266fe4b520056fca88823ba8f8ebe6` |
| `qwen2.5-0.5b/tokenizer.json` | 7,031,645 | `c0382117ea329cdf097041132f6d735924b697924d6f6fc3945713e96ce87539` |
| `qwen2.5-0.5b/tokenizer_config.json` | 7,305 | `5b5d4f65d0acd3b2d56a35b56d374a36cbc1c8fa5cf3b3febbbfabf22f359583` |
| `qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-q4_k_m.gguf` | 491,400,032 | `74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db` |
| `qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-q8_0.gguf` | 675,710,816 | `ca59ca7f13d0e15a8cfa77bd17e65d24f6844b554a7b6c12e07a5f89ff76844e` |
| `llama-3.2-1b/config.json` | 894 | `dfb67fd8afe73a1c75245824ef9d64a6ba8983025447e3bf76aa1ea57ee46152` |
| `llama-3.2-1b/generation_config.json` | 239 | `6d4f979915331212d7672c68b22a4ddad9e21ed8126cf2bd1ea6b2b88f595c1c` |
| `llama-3.2-1b/tokenizer.json` | 17,209,920 | `6b9e4e7fb171f92fd137b777cc2714bf87d11576700a1dcd7a399e7bbe39537b` |
| `llama-3.2-1b/tokenizer_config.json` | 54,669 | `9ddd255c19fe319c8d4e891163540382e9fbda99f394674f2a929efc47d57458` |
| `llama-3.2-1b/chat_template.jinja` | 3,827 | `5816fce10444e03c2e9ee1ef8a4a1ea61ae7e69e438613f3b17b69d0426223a4` |
| `llama-3.2-1b-gguf/Llama-3.2-1B-Instruct-Q4_K_M.gguf` | 807,694,464 | `6f85a640a97cf2bf5b8e764087b1e83da0fdb51d7c9fab7d0fece9385611df83` |
| `llama-3.2-3b-gguf/Llama-3.2-3B-Instruct-Q4_K_M.gguf` | 2,019,377,696 | `6c1a2b41161032677be168d354123594c0e6e67d2b9227c84f296ad037c728ff` |
| `smollm2-360m-gguf/SmolLM2-360M-Instruct-Q8_0.gguf` | 386,405,280 | `c004ac34cce45e03e4452bca472535bc371fcb0d07ae560bba2c57ce4a284b7b` |
| `smollm2-1.7b-gguf/SmolLM2-1.7B-Instruct-Q4_K_M.gguf` | 1,055,609,824 | `77665ea4815999596525c636fbeb56ba8b080b46ae85efef4f0d986a139834d7` |
| `qwen2.5-1.5b-gguf/qwen2.5-1.5b-instruct-q4_k_m.gguf` | 1,117,320,736 | `6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e` |
| `prosparse-1b/pytorch_model.bin` | 2,720,644,645 | `6dd932a34bea7eb041f248d38ef10b21c66fba6ee7689ec5049eb490606b7fd8` |
| `prosparse-1b/config.json` | 1,062 | `51bd73bdfa4aac57071fadadb13ab2c205b4547fddcd8bb699db1222645459d7` |
| `prosparse-1b/tokenizer.json` | 3,675,213 | `308fb207d85fca5b64b3f17c80daba1700a11651c0a2632cadaedb5f10fa3558` |
| `prosparse-1b/tokenizer.model` | 1,181,204 | `bb74d51116831c3bf65db812c553f94ab0c88dcf97a5bbb37e3504f6d359c530` |
| `prosparse-1b/tokenizer_config.json` | 932 | `bcdc6f267b05e1afd27fa622a62fea649bcb941e6dc705d2835883a0746192da` |
| `granite-1b-a400m/model.safetensors` | 2,669,283,096 | `ac02591061f1344027a7e7b11dbb4143f75f166c47dc09b742f5de3ab1dde1d1` |
| `granite-1b-a400m/config.json` | 889 | `f1b64813debfabeb9cc20f1a13ed8248da6774fe54e532d19912d4b3f2ab335d` |
| `granite-1b-a400m/generation_config.json` | 132 | `df006c64ad35b18712527cb5130a7a13a4d8a7c5c23653feea59be88e2e2a4ca` |
| `granite-1b-a400m/tokenizer.json` | 3,475,806 | `ed944c0b3d71e2d651a5ba0f8e7b350faff30031c8e3353de70b12b9c1bf5654` |
| `granite-1b-a400m/tokenizer_config.json` | 8,072 | `ab17e0d532ecf47e9d8451939dd81f25dd98c5fba4b6742584549bbf9c1f06b9` |
| `granite-1b-a400m-gguf/granite-3.1-1b-a400m-instruct-Q4_K_M.gguf` | 821,847,360 | `3a2ec1c2a78cb29d901e29bbf5162dcd03381e13803d2cbdcff838d4d08142eb` |
