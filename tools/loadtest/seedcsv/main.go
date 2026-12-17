// Command seedcsv streams CSV rows for the books table for bulk seeding.
package main

import (
	"encoding/csv"
	"flag"
	"fmt"
	"os"
	"strconv"
)

func main() {
	count := flag.Int("count", 1000000, "number of book rows to emit")
	start := flag.Int("start", 0, "ISBN/sequence start index")
	flag.Parse()
	if *count < 0 || *start < 0 {
		fmt.Fprintln(os.Stderr, "count/start must be >= 0")
		os.Exit(2)
	}
	writer := csv.NewWriter(os.Stdout)
	for index := *start; index < *start+*count; index++ {
		row := make([]string, 19)
		row[0] = fmt.Sprintf("00000000-0000-7000-8000-%012x", index)
		row[1] = isbn13(index)
		row[2] = fmt.Sprintf("Seed Book %06d", index)
		row[3] = ""
		row[4] = fmt.Sprintf(`["Seed Author %d"]`, index%1000)
		row[5] = "Seed Press"
		row[6] = strconv.Itoa(2000 + index%25)
		row[7] = strconv.Itoa(100 + index%900)
		row[8] = ""
		row[9] = fmt.Sprintf("Stress test catalog item %d", index)
		row[10] = ""
		row[11] = "seed"
		row[12] = "2020-01-01T00:00:00Z"
		row[13] = "2020-01-01T00:00:00Z"
		row[14] = "active"
		row[15] = "1"
		row[16] = "0"
		row[17] = "1"
		row[18] = "0"
		if err := writer.Write(row); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
	}
	writer.Flush()
	if err := writer.Error(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func isbn13(index int) string {
	// 978 + nine decimal digits gives a unique 12-digit payload for index < 1,000,000.
	payload := fmt.Sprintf("978%09d", index)
	sum := 0
	for i, digit := range payload {
		value, _ := strconv.Atoi(string(digit))
		if i%2 == 0 {
			sum += value
		} else {
			sum += value * 3
		}
	}
	check := (10 - sum%10) % 10
	return payload + strconv.Itoa(check)
}
