use rten::*; use rten_tensor::NdTensor; use std::sync::Arc;
fn main(){
 let mut o=ModelOptions::with_all_ops(); o.prepack_weights(true);
 let m=o.load_file("crates/editor/models/selfie.onnx").unwrap();
 let pool=Arc::new(ThreadPool::with_num_threads(2));
 let inp=||{let v:Vec<f32>=(0..3*65536).map(|n|((n*7919)%255) as f32/255.).collect();NdTensor::from_data([1,3,256,256],v)};
 let run=|ro:RunOptions|{m.run_n::<1>(vec![(m.input_ids()[0],inp().into())],[m.output_ids()[0]],Some(ro.with_thread_pool(Some(pool.clone())))).unwrap()};
 for _ in 0..20{run(RunOptions::default());}
 run(RunOptions::default().with_timing(true));
 run(RunOptions::default().with_verbose(true));
}
