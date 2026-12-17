// Command loadtest is a Go load/performance suite for Einsteinium Library.
package main

import (
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"
)

type Config struct {
	BaseURL         string
	Username        string
	Password        string
	Mode            string
	Concurrency     int
	Duration        time.Duration
	Warmup          time.Duration
	OutDir          string
	Insecure        bool
	Seed            bool
	SeedCount       int
	SeedCopies      int
	JournalUnit     string
	RequestTimeout  time.Duration
	Ramp            bool
	ConcurrencyList string
	StageDuration   time.Duration
}

func main() {
	cfg := Config{}
	flag.StringVar(&cfg.BaseURL, "base", "https://127.0.0.1:8443", "elib serve base URL")
	flag.StringVar(&cfg.Username, "user", "linlib", "login username")
	flag.StringVar(&cfg.Password, "password", "Changeme_123", "login password")
	flag.StringVar(&cfg.Mode, "mode", "mixed", "read|write|export|mixed")
	flag.IntVar(&cfg.Concurrency, "concurrency", 8, "worker count")
	flag.DurationVar(&cfg.Duration, "duration", 20*time.Second, "measured duration")
	flag.DurationVar(&cfg.Warmup, "warmup", 2*time.Second, "warmup duration")
	flag.StringVar(&cfg.OutDir, "out", "loadtest-results", "result directory")
	flag.BoolVar(&cfg.Insecure, "insecure", true, "skip TLS verification (self-signed CA)")
	flag.BoolVar(&cfg.Seed, "seed", false, "seed test books via API before test")
	flag.IntVar(&cfg.SeedCount, "seed-count", 8, "number of seed books")
	flag.IntVar(&cfg.SeedCopies, "seed-copies", 5, "copies per seed book")
	flag.StringVar(&cfg.JournalUnit, "journal-unit", "elib.service",
		"systemd user unit for log collection; empty disables")
	flag.DurationVar(&cfg.RequestTimeout, "timeout", 30*time.Second, "per-request timeout")
	flag.BoolVar(&cfg.Ramp, "ramp", false, "run increasing concurrency stages until an error")
	flag.StringVar(&cfg.ConcurrencyList, "concurrency-list", "16,32,64,128,256,512",
		"comma-separated concurrency levels for -ramp")
	flag.DurationVar(&cfg.StageDuration, "stage-duration", 10*time.Second, "duration per ramp stage")
	flag.Parse()

	if err := run(cfg); err != nil {
		fmt.Fprintf(os.Stderr, "loadtest failed: %v\n", err)
		os.Exit(1)
	}
}

func run(cfg Config) error {
	if err := os.MkdirAll(cfg.OutDir, 0o755); err != nil {
		return err
	}
	client, err := NewClient(cfg)
	if err != nil {
		return err
	}
	if err := client.Login(); err != nil {
		return fmt.Errorf("login: %w", err)
	}
	if cfg.Seed {
		if err := client.SeedBooks(cfg.SeedCount, cfg.SeedCopies); err != nil {
			return fmt.Errorf("seed: %w", err)
		}
	}
	books, err := client.ListBooks()
	if err != nil {
		return fmt.Errorf("list books: %w", err)
	}
	if cfg.Mode == "write" && len(books) == 0 {
		return fmt.Errorf("write mode requires seeded books; run with -seed first")
	}
	if cfg.Ramp {
		return runRamp(cfg, client, books)
	}
	fmt.Printf("loadtest: base=%s mode=%s concurrency=%d duration=%s books=%d\n",
		cfg.BaseURL, cfg.Mode, cfg.Concurrency, cfg.Duration, len(books))
	_, err = runStage(cfg, client, books)
	return err
}

func runStage(cfg Config, client *Client, books []Book) (*Report, error) {
	if err := os.MkdirAll(cfg.OutDir, 0o755); err != nil {
		return nil, err
	}
	metrics := NewMetrics(cfg.Concurrency)
	stageStarted := time.Now()
	warmCtx, warmCancel := context.WithTimeout(context.Background(), cfg.Warmup)
	if cfg.Warmup > 0 {
		runWorkers(warmCtx, cfg, client, books, metrics)
	}
	warmCancel()
	metrics.Reset()
	fmt.Printf("warmup done; measuring for %s at concurrency=%d\n", cfg.Duration, cfg.Concurrency)

	measureStarted := time.Now()
	measureCtx, cancel := context.WithTimeout(context.Background(), cfg.Duration)
	defer cancel()
	runWorkers(measureCtx, cfg, client, books, metrics)
	report := metrics.Snapshot(cfg, books, time.Since(measureStarted))
	if err := writeReport(cfg, report); err != nil {
		return nil, err
	}
	if cfg.JournalUnit != "" {
		collectJournal(cfg, stageStarted)
	}
	fmt.Print(report.Text())
	return report, nil
}

type rampStage struct {
	Concurrency int     `json:"concurrency"`
	Errors      int     `json:"errors"`
	RPS         float64 `json:"rps"`
	P95Ms       float64 `json:"p95_ms"`
	ReportDir   string  `json:"report_dir"`
	Report      *Report `json:"-"`
}

type rampResult struct {
	Mode       string      `json:"mode"`
	StoppedAt  int         `json:"stopped_at"`
	StopReason string      `json:"stop_reason"`
	Stages     []rampStage `json:"stages"`
}

func runRamp(cfg Config, client *Client, books []Book) error {
	levels, err := parseLevels(cfg.ConcurrencyList)
	if err != nil {
		return err
	}
	result := rampResult{Mode: cfg.Mode}
	for _, level := range levels {
		stageCfg := cfg
		stageCfg.Concurrency = level
		stageCfg.Duration = cfg.StageDuration
		stageCfg.OutDir = filepath.Join(cfg.OutDir, fmt.Sprintf("stage-%d", level))
		fmt.Printf("\n=== ramp stage concurrency=%d duration=%s ===\n", level, cfg.StageDuration)
		report, err := runStage(stageCfg, client, books)
		if err != nil {
			return err
		}
		stage := rampStage{
			Concurrency: level,
			Errors:      report.Totals.Errors,
			RPS:         report.Totals.RPS,
			P95Ms:       report.Totals.P95Ms,
			ReportDir:   stageCfg.OutDir,
			Report:      report,
		}
		result.Stages = append(result.Stages, stage)
		if report.Totals.Errors > 0 {
			result.StoppedAt = level
			result.StopReason = "errors"
			break
		}
	}
	if result.StopReason == "" {
		result.StopReason = "max-concurrency-reached"
	}
	raw, err := json.MarshalIndent(result, "", "  ")
	if err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(cfg.OutDir, "ramp.json"), raw, 0o644); err != nil {
		return err
	}
	return nil
}

func parseLevels(value string) ([]int, error) {
	var levels []int
	for _, raw := range strings.Split(value, ",") {
		raw = strings.TrimSpace(raw)
		if raw == "" {
			continue
		}
		level, err := strconv.Atoi(raw)
		if err != nil || level <= 0 {
			return nil, fmt.Errorf("invalid concurrency level: %s", raw)
		}
		levels = append(levels, level)
	}
	if len(levels) == 0 {
		return nil, fmt.Errorf("concurrency-list is empty")
	}
	return levels, nil
}

func runWorkers(ctx context.Context, cfg Config, client *Client, books []Book, metrics *Metrics) {
	var wg sync.WaitGroup
	for i := 0; i < cfg.Concurrency; i++ {
		wg.Add(1)
		go func(worker int) {
			defer wg.Done()
			book := Book{}
			if len(books) > 0 {
				book = books[worker%len(books)]
			}
			runWorker(ctx, worker, cfg.Mode, client, book, metrics)
		}(i)
	}
	wg.Wait()
}

func runWorker(ctx context.Context, worker int, mode string, client *Client, book Book, metrics *Metrics) {
	for {
		select {
		case <-ctx.Done():
			return
		default:
		}
		switch mode {
		case "read":
			client.ReadCycle(metrics)
		case "write":
			client.WriteCycle(worker, book, metrics)
		case "export":
			client.ExportCycle(metrics)
		case "mixed":
			switch (worker + int(metrics.Total())) % 10 {
			case 0:
				client.ExportCycle(metrics)
			case 1, 2:
				client.WriteCycle(worker, book, metrics)
			default:
				client.ReadCycle(metrics)
			}
		default:
			client.ReadCycle(metrics)
		}
	}
}

func writeReport(cfg Config, report *Report) error {
	jsonPath := filepath.Join(cfg.OutDir, "report.json")
	raw, err := json.MarshalIndent(report, "", "  ")
	if err != nil {
		return err
	}
	if err := os.WriteFile(jsonPath, raw, 0o644); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(cfg.OutDir, "summary.txt"), []byte(report.Text()), 0o644); err != nil {
		return err
	}
	return nil
}

func collectJournal(cfg Config, since time.Time) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	args := []string{"--user", "-u", cfg.JournalUnit, "--since", since.Format(time.RFC3339), "--no-pager"}
	output, err := exec.CommandContext(ctx, "journalctl", args...).CombinedOutput()
	path := filepath.Join(cfg.OutDir, "server.log")
	if err != nil {
		_ = os.WriteFile(path, append(output, []byte("\njournalctl error: "+err.Error()+"\n")...), 0o644)
		fmt.Fprintf(os.Stderr, "warning: collect journal failed: %v\n", err)
		return
	}
	_ = os.WriteFile(path, output, 0o644)
	fmt.Printf("server log: %s (%d bytes)\n", path, len(output))
}
