package main

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/signal"
	"syscall"
)

var errTooLarge = errors.New("too large")

func printValue(index *Index, key string, output io.Writer) (bool, error) {
	entry, found := index.Find(key)
	if !found {
		return false, nil
	}
	if _, err := entry.Value.WriteTo(output); err != nil {
		return true, err
	}
	_, err := io.WriteString(output, "\n")
	return true, err
}

func recordsCommand(args []string, output io.Writer) (int, error) {
	input, err := readRecords(args[1])
	if err != nil {
		return 1, err
	}
	index, err := parse(input)
	if err != nil {
		return 2, err
	}
	switch args[0] {
	case "records":
		if _, err := fmt.Fprintln(output, index.Count()); err != nil {
			return 1, err
		}
		for i := 0; i < index.Count(); i++ {
			if _, err := index.Entry(i).Key.WriteTo(output); err != nil {
				return 1, err
			}
			if _, err := io.WriteString(output, "\n"); err != nil {
				return 1, err
			}
		}
	case "query":
		found, err := printValue(index, args[2], output)
		if err != nil {
			return 1, err
		}
		if !found {
			return 3, nil
		}
	case "recover":
		found, err := printValue(index, "a", output)
		if err != nil {
			return 1, err
		}
		if !found || len(input) < 3 {
			return 1, errors.New("recover requires a value at byte 2")
		}
		// printValue's view is no longer used. IntoBytes clears the index,
		// but Go cannot prevent a different caller from retaining an old view.
		input = index.IntoBytes()
		input[2] = 'n'
		index, err = parse(input)
		if err != nil {
			return 2, err
		}
		if _, err := printValue(index, "a", output); err != nil {
			return 1, err
		}
	}
	return 0, nil
}

func run(args []string, stdin io.Reader, stdout, stderr io.Writer) int {
	if len(args) < 2 || (args[0] == "query" && len(args) != 3) ||
		(args[0] != "query" && len(args) != 2) {
		fmt.Fprintln(stderr, "usage: records FILE | query FILE KEY | recover FILE | pipeline CASE")
		return 1
	}
	output := bufio.NewWriter(stdout)
	status := 0
	var err error
	switch args[0] {
	case "records", "query", "recover":
		status, err = recordsCommand(args, output)
	case "pipeline":
		var input []byte
		input, err = io.ReadAll(stdin)
		if err == nil {
			var observation map[string]any
			observation, err = runPipeline(args[1], input)
			if err == nil {
				err = json.NewEncoder(output).Encode(observation)
			}
		}
	default:
		err = errors.New("unknown command")
	}
	if err == nil {
		err = output.Flush()
	}
	if err != nil {
		var parseError *ParseError
		switch {
		case errors.As(err, &parseError):
			fmt.Fprintln(stderr, parseError)
			return 2
		case errors.Is(err, errTooLarge):
			fmt.Fprintln(stderr, "too large")
		default:
			fmt.Fprintln(stderr, "io error")
		}
		return 1
	}
	return status
}

func main() {
	// The comparison CLI reports failed output instead of SIGPIPE termination.
	signal.Ignore(syscall.SIGPIPE)
	os.Exit(run(os.Args[1:], os.Stdin, os.Stdout, os.Stderr))
}
