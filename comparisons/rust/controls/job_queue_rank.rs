use std::cmp::Ordering;

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Rank<'table> {
    priority: u8,
    team: &'table [u8],
}

struct Job<'table> {
    number: usize,
    title: String,
    rank: Rank<'table>,
}

struct Sorted<'rows, T, K: ?Sized> {
    rows: &'rows [T],
    key: for<'a> fn(&'a T) -> &'a K,
    compare: fn(&K, &K) -> Ordering,
}

impl<'rows, T, K: Ord + ?Sized> Sorted<'rows, T, K> {
    fn new(rows: &'rows mut [T], key: for<'a> fn(&'a T) -> &'a K) -> Self {
        let compare: fn(&K, &K) -> Ordering = K::cmp;
        rows.sort_by(|a, b| compare(key(a), key(b)));
        Self { rows, key, compare }
    }

    fn find(&self, needle: &K) -> Option<&'rows T> {
        self.find_by(needle, self.compare)
    }

    fn find_by<Q: ?Sized>(
        &self,
        needle: &Q,
        compare: impl Fn(&K, &Q) -> Ordering,
    ) -> Option<&'rows T> {
        let key = self.key;
        let at = self
            .rows
            .partition_point(|row| compare(key(row), needle).is_lt());
        self.rows
            .get(at)
            .filter(|row| compare(key(row), needle).is_eq())
    }

    fn matches_by<Q: ?Sized>(
        &self,
        needle: &Q,
        compare: impl Fn(&K, &Q) -> Ordering,
    ) -> &'rows [T] {
        let key = self.key;
        let start = self
            .rows
            .partition_point(|row| compare(key(row), needle).is_lt());
        let len = self.rows[start..].partition_point(|row| !compare(key(row), needle).is_gt());
        &self.rows[start..start + len]
    }
}

fn lookup_rank<'rows, 'table>(
    sorted: &Sorted<'rows, Job<'table>, Rank<'table>>,
    priority: u8,
    team_byte: u8,
) -> &'rows [Job<'table>] {
    let team = [team_byte];
    let query = Rank {
        priority,
        team: &team,
    };
    sorted.matches_by(&query, |stored, query| {
        (stored.priority, stored.team).cmp(&(query.priority, query.team))
    })
}

fn main() {
    let mut teams = *b"wo";
    let mut jobs = [(1, "lint", 1, 1), (2, "build", 2, 0), (3, "build", 1, 1)].map(
        |(number, title, priority, i)| Job {
            number,
            title: title.into(),
            rank: Rank {
                priority,
                team: &teams[i..i + 1],
            },
        },
    );
    let found = {
        let by_title = Sorted::new(&mut jobs, |job| job.title.as_str());
        let query = String::from("build");
        by_title.find(&query).unwrap()
    };
    assert_eq!(found.number, 2);
    let by_rank = Sorted::new(&mut jobs, |job| &job.rank);
    let [first, second] = lookup_rank(&by_rank, 1, b'o') else {
        panic!("expected two rank matches");
    };
    assert_eq!((first.number, second.number), (3, 1));
    assert_eq!(first.rank.team, b"o");
    assert!(lookup_rank(&by_rank, 3, b'o').is_empty());
    drop(jobs);
    teams[1] = b'x';
    assert_eq!(teams, *b"wx");
}
