# Model of the strong noise filter

`dpdfnet2.model` is DPDFNet-2 for 48 kHz by Ceva: the file `dpdfnet2_48khz_hr.onnx` from [Hugging Face](https://huggingface.co/Ceva-IP/DPDFNet), code on [GitHub](https://github.com/ceva-ip/DPDFNet), [Apache License 2.0](LICENSE).

Changed for OpenGameBar: `half.py` stores its numbers with 16 instead of 32 bit. That halves the file. `src/network.rs` runs the model and `src/strong.rs` cuts the sound into blocks for it.

`ogb licenses` prints the licence.
