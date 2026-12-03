use std::cmp::Ordering;

struct Job {
    number: usize,
    line: String,
    divider: usize,
}
impl Job {
    fn title(&self) -> &[u8] {
        &self.line.as_bytes()[self.divider + 1..]
    }
    fn team(&self) -> &[u8] {
        &self.line.as_bytes()[..self.divider]
    }
}

struct Sorted<'a, T, K: ?Sized> {
    data: &'a [T],
    key: for<'b> fn(&'b T) -> &'b K,
}
impl<'a, T, K: Ord + ?Sized> Sorted<'a, T, K> {
    fn new(data: &'a mut [T], key: for<'b> fn(&'b T) -> &'b K) -> Self {
        // Use the same stable short-list algorithm as the example. Standard
        // slice::sort_by can also express the key comparison directly.
        for i in 1..data.len() {
            let mut j = i;
            while j > 0 && key(&data[j]).cmp(key(&data[j - 1])) == Ordering::Less {
                data.swap(j, j - 1);
                j -= 1;
            }
        }
        Self { data, key }
    }

    fn find(&self, query: &K) -> Option<&'a T> {
        let key = self.key;
        let i = self.data.partition_point(|row| key(row) < query);
        self.data.get(i).filter(|row| key(row) == query)
    }
}

fn main() {
    let mut jobs: Vec<Job> = "ops lint\nweb build\nops build\ndata index"
        .lines()
        .enumerate()
        .map(|(i, line)| Job {
            number: i + 1,
            line: line.into(),
            divider: line.find(' ').unwrap(),
        })
        .collect();
    let found = {
        let by_title = Sorted::new(&mut jobs, Job::title);
        assert!(by_title.find(b"archive").is_none());
        assert!(by_title.find(b"scan").is_none());
        let query = b"build".to_vec();
        by_title.find(&query).unwrap()
    };
    assert_eq!((found.number, found.team()), (2, b"web".as_slice()));
    let by_team = Sorted::new(&mut jobs, Job::team);
    let found = by_team.find(b"ops").unwrap();
    assert_eq!((found.number, found.title()), (3, b"build".as_slice()));
}
