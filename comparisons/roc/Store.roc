Store := [].{
	# The rejected T is returned, not reconstructed from a diagnostic.
	insert = |items, limit, item| if items.len() >= limit {
		Err({ item, cause: "Policy" })
	} else {
		Ok(items.append(item))
	}
}

expect Store.insert([], 0, { token: 7 }) == Err({ item: { token: 7 }, cause: "Policy" })
