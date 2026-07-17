//! Integration tests for the primitive binary operator blocks
//! ([`aether::blocks::transform::operator`]) and their vectorized
//! counterparts ([`aether::blocks::transform::vector_operator`]),
//! exercised entirely through the public API.

use aether::Flowgraph;
use aether::blocks::{
    Add, Divide, Max, Min, Multiply, Subtract, VecAdd, VecDivide, VecMax, VecMin, VecMultiply,
    VecSubtract, VectorSink, VectorSource,
};

fn run_scalar_op<B: aether::Block + 'static>(op: B, xs: Vec<f32>, ys: Vec<f32>) -> Vec<f32> {
    let mut fg = Flowgraph::new();
    let x = fg.add(VectorSource::new("x", xs));
    let y = fg.add(VectorSource::new("y", ys));
    let op = fg.add(op);
    let sink = fg.add(VectorSink::<f32>::new("out"));

    fg.connect(x, 0, op, 0).unwrap();
    fg.connect(y, 0, op, 1).unwrap();
    fg.connect(op, 0, sink, 0).unwrap();
    fg.run();

    fg.get::<VectorSink<f32>>(sink).unwrap().data().to_vec()
}

#[test]
fn add_sums_pairwise() {
    let out = run_scalar_op(Add::new("add"), vec![1.0, 2.0, 3.0], vec![10.0, 20.0, 30.0]);
    assert_eq!(out, vec![11.0, 22.0, 33.0]);
}

#[test]
fn subtract_takes_first_minus_second() {
    let out = run_scalar_op(
        Subtract::new("sub"),
        vec![10.0, 20.0, 30.0],
        vec![1.0, 2.0, 3.0],
    );
    assert_eq!(out, vec![9.0, 18.0, 27.0]);
}

#[test]
fn multiply_multiplies_pairwise() {
    let out = run_scalar_op(
        Multiply::new("mul"),
        vec![2.0, 3.0, 4.0],
        vec![5.0, 6.0, 7.0],
    );
    assert_eq!(out, vec![10.0, 18.0, 28.0]);
}

#[test]
fn divide_divides_first_by_second() {
    let out = run_scalar_op(
        Divide::new("div"),
        vec![10.0, 9.0, 8.0],
        vec![2.0, 3.0, 4.0],
    );
    assert_eq!(out, vec![5.0, 3.0, 2.0]);
}

#[test]
fn max_takes_the_larger() {
    let out = run_scalar_op(Max::new("max"), vec![1.0, 5.0, 3.0], vec![4.0, 2.0, 3.0]);
    assert_eq!(out, vec![4.0, 5.0, 3.0]);
}

#[test]
fn min_takes_the_smaller() {
    let out = run_scalar_op(Min::new("min"), vec![1.0, 5.0, 3.0], vec![4.0, 2.0, 3.0]);
    assert_eq!(out, vec![1.0, 2.0, 3.0]);
}

#[test]
fn scalar_op_truncates_to_shorter_stream() {
    // "y" closes after 2 items, so the 3rd item on "x" is never paired.
    let out = run_scalar_op(Add::new("add"), vec![1.0, 2.0, 3.0], vec![10.0, 20.0]);
    assert_eq!(out, vec![11.0, 22.0]);
}

// --- Vectorized operators --------------------------------------------------

fn run_vector_op<B: aether::Block + 'static>(
    op: B,
    xs: Vec<Vec<f32>>,
    ys: Vec<Vec<f32>>,
) -> Vec<Vec<f32>> {
    let mut fg = Flowgraph::new();
    let x = fg.add(VectorSource::new("x", xs));
    let y = fg.add(VectorSource::new("y", ys));
    let op = fg.add(op);
    let sink = fg.add(VectorSink::<Vec<f32>>::new("out"));

    fg.connect(x, 0, op, 0).unwrap();
    fg.connect(y, 0, op, 1).unwrap();
    fg.connect(op, 0, sink, 0).unwrap();
    fg.run();

    fg.get::<VectorSink<Vec<f32>>>(sink)
        .unwrap()
        .data()
        .to_vec()
}

#[test]
fn vec_add_sums_frames_element_wise() {
    let out = run_vector_op(
        VecAdd::new("vadd"),
        vec![vec![1.0, 2.0, 3.0], vec![0.0, 0.0]],
        vec![vec![10.0, 20.0, 30.0], vec![1.0, 1.0]],
    );
    assert_eq!(out, vec![vec![11.0, 22.0, 33.0], vec![1.0, 1.0]]);
}

#[test]
fn vec_subtract_subtracts_frames_element_wise() {
    let out = run_vector_op(
        VecSubtract::new("vsub"),
        vec![vec![10.0, 20.0]],
        vec![vec![1.0, 2.0]],
    );
    assert_eq!(out, vec![vec![9.0, 18.0]]);
}

#[test]
fn vec_multiply_multiplies_frames_element_wise() {
    let out = run_vector_op(
        VecMultiply::new("vmul"),
        vec![vec![2.0, 3.0]],
        vec![vec![5.0, 6.0]],
    );
    assert_eq!(out, vec![vec![10.0, 18.0]]);
}

#[test]
fn vec_divide_divides_frames_element_wise() {
    let out = run_vector_op(
        VecDivide::new("vdiv"),
        vec![vec![10.0, 9.0]],
        vec![vec![2.0, 3.0]],
    );
    assert_eq!(out, vec![vec![5.0, 3.0]]);
}

#[test]
fn vec_max_takes_larger_element_wise() {
    let out = run_vector_op(
        VecMax::new("vmax"),
        vec![vec![1.0, 5.0]],
        vec![vec![4.0, 2.0]],
    );
    assert_eq!(out, vec![vec![4.0, 5.0]]);
}

#[test]
fn vec_min_takes_smaller_element_wise() {
    let out = run_vector_op(
        VecMin::new("vmin"),
        vec![vec![1.0, 5.0]],
        vec![vec![4.0, 2.0]],
    );
    assert_eq!(out, vec![vec![1.0, 2.0]]);
}

#[test]
#[should_panic(expected = "paired frames have different lengths")]
fn vec_op_panics_on_mismatched_frame_lengths() {
    run_vector_op(
        VecAdd::new("vadd"),
        vec![vec![1.0, 2.0, 3.0]],
        vec![vec![1.0, 2.0]],
    );
}
