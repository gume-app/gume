# Models

`selfie.onnx` finds people in a picture, for removing the background. It is
MediaPipe's selfie segmentation by Google, licensed under Apache-2.0 (see
`LICENSE-APACHE`), unchanged from its ONNX conversion at
[onnx-community/mediapipe_selfie_segmentation](https://huggingface.co/onnx-community/mediapipe_selfie_segmentation),
revision `be49485c8e027524be38591817fc5cd31bd9d00e`, SHA-256
`3241ac4ad8aa35bdaf33946776db29f7c283a413aa0b0dacb9483594b4531aad`.

It is built into the app. The other models are downloaded on first use: see
`src/cutout.rs` and `src/autocaption.rs`.
