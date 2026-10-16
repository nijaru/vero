module Tests where

import Control.Exception (throwIO, try)
import Control.Monad (unless)
import qualified Data.ByteString as B
import Data.IORef
import Output
import Pipeline
import Records
import Source

check :: Bool -> String -> IO ()
check ok message = unless ok (throwIO (Failed message))

leaseAndRecovery :: IO ()
leaseAndRecovery = do
  backing <- newBuffer 4
  pool <- newPool backing
  src <- framed (B.pack [2,0,3,2,1,10,2,1,20]) pool
  let select r = pure (kind r == 1)
  Just first <- nextSelected (source src) select
  record <- decode first
  let View actual _ _ = payload record
  check (actual == backing) "selected frame copied scratch payload"
  (outs, returns) <- poolCounts pool
  check (outs == 2 && returns == 1) "rejected lease did not return before next"
  releaseItem first
  Just second <- nextSelected (source src) select
  stale <- viewBytes (payload record)
  check (stale == [1,20]) "live backing stale view did not observe reuse"
  releaseItem second
  closePool pool
  input <- newBuffer 6
  sequence_ [writeByte input i b | (i,b) <- zip [0..] [97,61,111,108,100,10]]
  index <- parse input 6
  Just old <- findValue index "a"
  absent <- findValue index "\x0161"
  check (case absent of Nothing -> True; _ -> False) "Unicode query truncated to an ASCII key"
  let (owner, _) = recover index
  check (owner == input) "recovery cloned owner"
  writeByte owner 2 110
  observed <- viewBytes old
  check (observed == [110,108,100]) "recovery alias must be disclosed, not statically invalidated"

scripted :: Writer -> [(Int, Maybe String)] -> IO Writer
scripted writer steps = do
  remaining <- newIORef steps
  let write bytes = do
        script <- readIORef remaining
        case script of
          [] -> writeSome writer bytes
          (n, err):rest -> do
            writeIORef remaining rest
            Progress actual downstream <- writeSome writer (take n bytes)
            pure (Progress actual (case downstream of Nothing -> err; _ -> downstream))
  pure (Writer write (flush writer))

drainProgress :: IO ()
drainProgress = do
  -- Earlier short success PLUS an error accepting another prefix in the same drain.
  sequence_ [one (Just "Refused") [] 2, one Nothing [20] 1]
  where
    one err suffix expected = do
      sink <- memory 8 (-1) 0
      writer <- scripted (memoryWriter sink) [(1, Nothing), (if err == Nothing then 0 else 1, err)]
      output <- newBuffered writer
      requireWrite (bufferedWriter output) [10,20]
      Progress n failed <- drain output
      check (n == expected && failed /= Nothing) "drain lost cumulative progress or zero-progress error"
      retained <- pending output
      check (retained == suffix) "incorrect retained suffix"
      Right _ <- finish output
      bytes <- memoryOutput sink
      flushes <- readIORef (flushCount sink)
      check (bytes == [10,20] && flushes == 1) "retry lost or duplicated prefix"

newInputAndBodyFailure :: IO ()
newInputAndBodyFailure = do
  sink <- memory 8 1 0
  output <- newBuffered (memoryWriter sink)
  requireWrite (bufferedWriter output) [10,20]
  result <- writeAll (bufferedWriter output) [30]
  suffix <- pending output
  check (result == Progress 0 (Just "Refused") && suffix == [20]) "failed old drain accepted new input"
  requireWrite (bufferedWriter output) [30]
  Right _ <- finish output
  bytes <- memoryOutput sink
  check (bytes == [10,20,30]) "new input retry corrupted prefix"
  bodySink <- memory 8 (-1) 0
  bodyOutput <- newBuffered (memoryWriter bodySink)
  disposed <- newIORef False
  result2 <- try (withBuffer bodyOutput (do
    requireWrite (bufferedWriter bodyOutput) [10,20,30]
    throwIO (Fault "body")) (\() -> writeIORef disposed True)) :: IO (Either Fault (Outcome ()))
  case result2 of
    Left (Fault "body") -> pure ()
    _ -> throwIO (Failed "lost body failure")
  emitted <- memoryOutput bodySink
  flushes <- readIORef (flushCount bodySink)
  didDispose <- readIORef disposed
  check (emitted == [10,20] && flushes == 0 && not didDispose) "body failure flushed/disposed nonexistent success"

completionLifetime :: IO ()
completionLifetime = mapM_ one [False,True]
  where
    one failFlush = do
      guard <- newIORef True
      destroyed <- newIORef (0 :: Int)
      sink <- memory 8 (-1) (if failFlush then 1 else 0)
      let writer = (memoryWriter sink) { flush = do
            alive <- readIORef guard
            check alive "held success disposed before completion ran"
            flush (memoryWriter sink) }
          dispose actual = do
            check (actual == guard) "success replaced instead of transferred"
            alive <- readIORef actual
            check alive "double disposal"
            writeIORef actual False
            modifyIORef' destroyed (+1)
      output <- newBuffered writer
      result <- withBuffer output (requireWrite (bufferedWriter output) [9] >> pure guard) dispose
      case result of
        CompletionFailed (FinishError held _) | failFlush -> do
          check (pendingCount held == pendingCount output) "completion error replaced output"
          live <- readIORef (bufferLive held)
          count <- readIORef destroyed
          check (live && count == 1) "failed completion lost buffer or failed to dispose success"
        Completed actual _ | not failFlush -> do
          count <- readIORef destroyed
          check (actual == guard && count == 0) "successful completion disposed transferred guard"
          dispose actual
        _ -> throwIO (Failed "wrong completion outcome")

main :: IO ()
main = do
  leaseAndRecovery
  drainProgress
  newInputAndBodyFailure
  completionLifetime
  putStrLn "Haskell focused controls passed"
