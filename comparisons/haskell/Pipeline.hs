{-# LANGUAGE BangPatterns #-}
module Pipeline where

import Control.Exception
import Control.Monad (unless)
import qualified Data.ByteString as B
import Data.IORef
import Data.Word
import Output
import Records
import Source

data Json = Object [(String, Json)] | Array [Json] | Number Int | Text String | Boolean Bool

render :: Json -> String
render (Object fields) = "{" ++ join [show k ++ ":" ++ render v | (k,v) <- fields] ++ "}"
render (Array items) = "[" ++ join (map render items) ++ "]"
render (Number n) = show n
render (Text s) = show s
render (Boolean b) = if b then "true" else "false"

join :: [String] -> String
join [] = ""
join (x:xs) = x ++ concatMap (',' :) xs

numbers :: [Word8] -> Json
numbers = Array . map (Number . fromIntegral)

data Row = Row !Word8 ![Word8] deriving (Show, Eq)
rowJson :: Row -> Json
rowJson (Row v bytes) = Object [("value", Number (fromIntegral v)), ("payload", numbers bytes)]

-- Explicit ownership copy: no scratch-buffer view enters the persistent store.
own :: Record -> IO Row
own record = do
  bytes <- viewBytes (payload record)
  _ <- evaluate (sum (map fromIntegral bytes) :: Int) -- force all reads before release
  pure (Row (value record) bytes)

data Stats = Stats { acceptedRows :: !Int, sumValues :: !Int } deriving (Show, Eq)
data Report = Report !Stats !Int deriving (Show, Eq)
data Phase = Before | After deriving Eq

type Account = Phase -> Word8 -> IO ()

account :: IORef Int -> IORef Stats -> Account
account calls stats phase v = do
  modifyIORef' calls (+ 1)
  if phase == After then modifyIORef' stats $ \(Stats count total) ->
    Stats (count + 1) (total + fromIntegral v)
  else pure ()

data Issue = Rejected !(Refused Row) | Failed !String
instance Show Issue where
  show (Rejected r) = cause r
  show (Failed e) = e
instance Exception Issue

requireWrite :: Writer -> [Word8] -> IO ()
requireWrite writer bytes = do
  Progress _ err <- writeAll writer bytes
  maybe (pure ()) (throwIO . Failed) err

processItem :: Message a => a -> Account -> Store Row -> Buffered -> IO Int
processItem item accounting target output = flip finally (releaseItem item) $ do
  record <- decode item
  accounting Before (value record)
  row <- own record
  inserted <- insert target row
  either (throwIO . Rejected) pure inserted
  requireWrite (bufferedWriter output) [value record]
  accounting After (value record)
  foldView (\total b -> total + fromIntegral b) 0 (payload record)

process :: Message a => Source a -> IORef Stats -> Account -> (Record -> IO Bool)
        -> Store Row -> Buffered -> IO Report
process src stats accounting select target output = go 0
  where
    go !total = do
      selected <- nextSelected src select
      case selected of
        Nothing -> Report <$> readIORef stats <*> pure total
        Just item -> do
          n <- processItem item accounting target output
          go (total + n)

-- Generic forwarding exercises the same returning-item API, not another loop.
forwardProcess :: Message a => Source a -> IORef Stats -> Account -> (Record -> IO Bool)
               -> Store Row -> Buffered -> IO Report
forwardProcess = process

reusable :: Pool a -> IO Bool
reusable pool = withLease pool (const (pure True))

pipelineRecords :: String -> B.ByteString -> IO Json
pipelineRecords name input = do
  backing <- newBuffer 4
  pool <- newPool backing
  src <- framed input pool
  stats <- newIORef (Stats 0 0)
  calls <- newIORef 0
  target <- newStore (if name == "refused_item" then 1 else 8)
  sink <- memory 8 (-1) 0
  output <- newBuffered (memoryWriter sink)
  let minimumValue = if name == "threshold" then 20 else 10
      select r = pure (kind r == 1 && value r >= minimumValue)
      body = forwardProcess (source src) stats (account calls stats) select target output
  result <- try (withBuffer output body (const (pure ()))) :: IO (Either SomeException (Outcome Report))
  rows <- Array . map rowJson <$> stored target
  emitted <- numbers <$> memoryOutput sink
  Stats acceptedCount total <- readIORef stats
  audit <- readIORef calls
  case name of
    "success" -> success result pool backing src rows emitted audit sink
    "threshold" -> success result pool backing src rows emitted audit sink
    "refused_item" -> case result of
      Left e | Just (Rejected r) <- fromException e -> do
        free <- reusable pool
        pure (Object [("error", Text (cause r)), ("refused", rowJson (refused r)),
                      ("rows", rows), ("accepted", Number acceptedCount), ("sum", Number total),
                      ("audit_calls", Number audit), ("output", emitted), ("pool_reusable", Boolean free)])
      _ -> throwIO (Failed "expected refusal")
    _ -> case result of
      Left e | Just (Fault reason) <- fromException e -> do
        pos <- readIORef (cursor src)
        free <- reusable pool
        pure (Object [("error", Text reason), ("cursor", Number pos), ("rows", rows),
                      ("output", emitted), ("pool_reusable", Boolean free)])
      _ -> throwIO (Failed "expected read/parse failure")
  where
    success (Right (Completed (Report (Stats n total) checksum) _)) pool backing src rows emitted audit sink = do
      withLease pool $ \lease -> getLease lease >>= \bytes -> writeByte bytes 3 99
      reused <- withLease pool $ \lease -> getLease lease >>= \bytes -> (== 99) <$> readByte bytes 3
      closePool pool
      lastByte <- readByte backing 3
      (outs, returns) <- poolCounts pool
      count <- readIORef (frames src)
      flushes <- readIORef (flushCount sink)
      pure (Object [("accepted", Number n), ("sum", Number total), ("checksum", Number checksum),
                    ("audit_calls", Number audit), ("frames", Number count), ("rows", rows),
                    ("output", emitted), ("flushes", Number flushes), ("reused", Boolean reused),
                    ("backing", Number (fromIntegral lastByte)), ("checkouts", Number outs),
                    ("returns", Number returns)])
    success _ _ _ _ _ _ _ _ = throwIO (Failed "expected successful completion")

borrowedRefusal :: IO Json
borrowedRefusal = do
  backing <- newBuffer 4
  pool <- newPool backing
  (identity, original) <- withLease pool $ \lease -> do
    target <- newStore 0
    result <- insert target lease
    case result of
      Left rejection -> do
        let actual = refused rejection
        buffer <- getLease actual
        writeByte buffer 0 7
        pure (sameLease actual lease, buffer)
      Right () -> throwIO (Failed "expected lease refusal")
  (reused, v) <- withLease pool $ \lease -> do
    buffer <- getLease lease
    byte <- readByte buffer 0
    pure (buffer == original, byte)
  closePool pool
  pure (Object [("refused_identity", Boolean identity), ("reused", Boolean reused),
                ("value", Number (fromIntegral v))])

retryOutput :: String -> IO Json
retryOutput name = do
  sink <- memory 8 (if name == "partial_write_retry" then 1 else -1)
                   (if name == "empty_buffer_retries_flush" then 1 else 0)
  writer <- if name == "error_with_prefix_retry" then prefixError (memoryWriter sink)
            else pure (memoryWriter sink)
  output <- newBuffered writer
  requireWrite (bufferedWriter output) [10,20]
  failed <- finish output
  case failed of
    Right _ -> throwIO (Failed "expected completion failure")
    Left (FinishError held _) -> do
      before <- length <$> memoryOutput sink
      suffix <- pending held
      retried <- finish held
      case retried of
        Left _ -> throwIO (Failed "retry failed")
        Right _ -> do
          emitted <- memoryOutput sink
          flushes <- readIORef (flushCount sink)
          pure (Object [("accepted_before_retry", Number before), ("pending_before_retry", numbers suffix),
                        ("output", numbers emitted), ("flushes", Number flushes)])

completionFailure :: IO Json
completionFailure = do
  destroyed <- newIORef 0
  live <- newIORef True
  let dispose guard = do
        alive <- readIORef guard
        unless alive (throwIO (Failed "double disposal"))
        writeIORef guard False
        modifyIORef' destroyed (+ 1)
  sink <- memory 8 (-1) 1
  output <- newBuffered (memoryWriter sink)
  result <- withBuffer output (requireWrite (bufferedWriter output) [9] >> pure live) dispose
  case result of
    CompletionFailed (FinishError held _) -> do
      emitted <- memoryOutput sink
      count <- readIORef destroyed
      flushes <- readIORef (flushCount sink)
      suffix <- pending held
      pure (Object [("output", numbers emitted), ("destroyed", Number count),
                    ("flushes", Number flushes), ("pending", numbers suffix)])
    _ -> throwIO (Failed "expected completion failure")

runPipeline :: String -> B.ByteString -> IO Json
runPipeline name input
  | name `elem` ["success", "threshold", "refused_item", "parse_error_returns_buffer",
                 "too_long_returns_buffer", "truncated_returns_buffer"] = pipelineRecords name input
  | name == "borrowed_refusal" = borrowedRefusal
  | name `elem` ["partial_write_retry", "error_with_prefix_retry", "empty_buffer_retries_flush"] = retryOutput name
  | name == "completion_failure_destroys_success" = completionFailure
  | otherwise = throwIO (Failed "unknown pipeline")
