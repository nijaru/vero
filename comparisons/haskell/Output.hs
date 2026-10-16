{-# LANGUAGE BangPatterns #-}
module Output where

import Control.Exception
import Control.Monad (when)
import Data.IORef
import Data.Word
import Records
import Source (Fault(..))

data Progress = Progress { accepted :: !Int, problem :: !(Maybe String) } deriving (Show, Eq)
data Writer = Writer { writeSome :: [Word8] -> IO Progress, flush :: IO (Maybe String) }

writeAll :: Writer -> [Word8] -> IO Progress
writeAll writer = go 0
  where
    go !done [] = pure (Progress done Nothing)
    go !done bytes = do
      Progress n err <- writeSome writer bytes
      when (n < 0 || n > length bytes) (throwIO (Fault "invalid writer progress"))
      let !total = done + n
      case err of
        Just e -> pure (Progress total (Just e))
        Nothing | n == 0 -> pure (Progress total (Just "NoProgress"))
                | otherwise -> go total (drop n bytes)

data Memory = Memory
  { memoryWriter :: !Writer, memoryOutput :: IO [Word8], flushCount :: !(IORef Int) }

memory :: Int -> Int -> Int -> IO Memory
memory capacity initialAllowance initialFailures = do
  backing <- newBuffer capacity
  written <- newIORef 0
  allowance <- newIORef initialAllowance
  failures <- newIORef initialFailures
  flushes <- newIORef 0
  let write bytes = do
        used <- readIORef written
        left <- readIORef allowance
        if null bytes then pure (Progress 0 Nothing)
        else if left == 0 then do
          writeIORef allowance (-1)
          pure (Progress 0 (Just "Refused"))
        else do
          let n = minimum [length bytes, capacity - used, if left > 0 then left else capacity]
          if n == 0 then pure (Progress 0 (Just "NoSpace")) else do
            sequence_ [writeByte backing (used + i) b | (i, b) <- zip [0..] (take n bytes)]
            writeIORef written (used + n)
            when (left > 0) (writeIORef allowance (left - n))
            pure (Progress n Nothing)
      complete = do
        modifyIORef' flushes (+ 1)
        remaining <- readIORef failures
        if remaining > 0 then writeIORef failures (remaining - 1) >> pure (Just "Downstream")
        else pure Nothing
      observe = readIORef written >>= \n -> viewBytes (View backing 0 n)
  pure (Memory (Writer write complete) observe flushes)

prefixError :: Writer -> IO Writer
prefixError writer = do
  armed <- newIORef True
  let write bytes = do
        first <- readIORef armed
        if first && not (null bytes) then do
          writeIORef armed False
          Progress n err <- writeSome writer (take 1 bytes)
          pure (Progress n (case err of Nothing -> Just "Refused"; _ -> err))
        else writeSome writer bytes
  pure (Writer write (flush writer))

data Buffered = Buffered
  { bufferSink :: !Writer, bufferBytes :: !Buffer, pendingCount :: !(IORef Int)
  , bufferLive :: !(IORef Bool) }

data FinishError = FinishError !Buffered !String

data Outcome a = CompletionFailed !FinishError | Completed a !Writer

newBuffered :: Writer -> IO Buffered
newBuffered sink = Buffered sink <$> newBuffer 2 <*> newIORef 0 <*> newIORef True

ensureLive :: Buffered -> IO ()
ensureLive buffer = readIORef (bufferLive buffer) >>= \live ->
  when (not live) (throwIO (Fault "completed buffer"))

pending :: Buffered -> IO [Word8]
pending b = readIORef (pendingCount b) >>= \n -> viewBytes (View (bufferBytes b) 0 n)

drain :: Buffered -> IO Progress
drain b = do
  ensureLive b
  bytes <- pending b
  result@(Progress sent _) <- writeAll (bufferSink b) bytes
  -- Compact only the unaccepted suffix, including on a same-call prefix error.
  sequence_ [writeByte (bufferBytes b) i v | (i, v) <- zip [0..] (drop sent bytes)]
  writeIORef (pendingCount b) (length bytes - sent)
  pure result

bufferedWriter :: Buffered -> Writer
bufferedWriter b = Writer write complete
  where
    write bytes = do
      ensureLive b
      n <- readIORef (pendingCount b)
      if null bytes then pure (Progress 0 Nothing) else do
        Progress _ err <- if n == 2 then drain b else pure (Progress 0 Nothing)
        case err of
          Just e -> pure (Progress 0 (Just e)) -- no NEW input accepted
          Nothing -> do
            count <- readIORef (pendingCount b)
            let selected = take (2 - count) bytes
            sequence_ [writeByte (bufferBytes b) (count + i) v | (i, v) <- zip [0..] selected]
            writeIORef (pendingCount b) (count + length selected)
            pure (Progress (length selected) Nothing)
    complete = do
      Progress _ err <- drain b
      case err of
        Just _ -> pure err
        Nothing -> flush (bufferSink b)

finish :: Buffered -> IO (Either FinishError Writer)
finish b = do
  err <- flush (bufferedWriter b)
  case err of
    Just e -> pure (Left (FinishError b e))
    Nothing -> writeIORef (bufferLive b) False >> pure (Right (bufferSink b))

-- The body owns partial resources on body failure. On completion failure the
-- successful value has transferred here and must be disposed deterministically.
withBuffer :: Buffered -> IO a -> (a -> IO ()) -> IO (Outcome a)
withBuffer b body dispose = do
  let discard = writeIORef (pendingCount b) 0 >> writeIORef (bufferLive b) False
  value <- body `onException` discard
  completed <- finish b `onException` dispose value
  case completed of
    Left failure -> dispose value >> pure (CompletionFailed failure)
    Right sink -> pure (Completed value sink)
