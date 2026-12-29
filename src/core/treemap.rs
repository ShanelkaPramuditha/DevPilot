//! Divides an area into blocks whose sizes match numbers.

/// Left, top, width and height.
pub type Block = [f32; 4];

/// Places one block for each size, which must be sorted from large to small. They fill the area and
/// are kept as square as possible, so they are easy to compare and to click.
pub fn layout(sizes: &[u64], area: Block) -> Vec<Block> {
    let total: f64 = sizes.iter().map(|&size| size as f64).sum();
    let [mut left, mut top, mut width, mut height] = area.map(f64::from);
    if total <= 0.0 || width <= 0.0 || height <= 0.0 {
        return vec![[area[0], area[1], 0.0, 0.0]; sizes.len()];
    }

    let scale = width * height / total;
    let areas: Vec<f64> = sizes.iter().map(|&size| size as f64 * scale).collect();
    let mut blocks = Vec::with_capacity(sizes.len());
    while blocks.len() < areas.len() {
        // A row along the shorter side takes more blocks for as long as that makes them squarer.
        let rest = &areas[blocks.len()..];
        let side = width.min(height);
        let (mut count, mut sum) = (1, rest[0]);
        while let Some(&next) = rest.get(count) {
            if worst(rest[0], next, sum + next, side) > worst(rest[0], rest[count - 1], sum, side) {
                break;
            }
            sum += next;
            count += 1;
        }

        let depth = if side > 0.0 { sum / side } else { 0.0 };
        let mut along = 0.0;
        for &area in &rest[..count] {
            let length = if sum > 0.0 { side * area / sum } else { 0.0 };
            let block =
                if width >= height { [left, top + along, depth, length] } else { [left + along, top, length, depth] };
            blocks.push(block.map(|number| number as f32));
            along += length;
        }
        if width >= height {
            left += depth;
            width = (width - depth).max(0.0);
        } else {
            top += depth;
            height = (height - depth).max(0.0);
        }
    }
    blocks
}

/// How far the least square block of a row is from a square, by the largest and smallest area in it.
fn worst(largest: f64, smallest: f64, sum: f64, side: f64) -> f64 {
    if smallest <= 0.0 || sum <= 0.0 {
        return f64::INFINITY;
    }
    let (side, sum) = (side * side, sum * sum);
    (side * largest / sum).max(sum / (side * smallest))
}
